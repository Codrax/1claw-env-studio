// Headless commands. No args opens the app.
//
//   env-studio diff shop-api staging production --keys    (exit 1 on drift, for CI)
//   env-studio pull shop-api development -o .env
//   env-studio push shop-api staging .env.staging --dry-run
//   env-studio run shop-api production -- ./server

use crate::api::{Client, Credentials, KeyKind, Snapshot, find_vault};
use crate::config::{self, Settings};
use crate::envs::{self, Change};
use std::io::IsTerminal;

const HELP: &str = "env-studio: environment variables in 1Claw vaults

usage:
  env-studio                                  open the app
  env-studio vaults                           list vaults
  env-studio envs VAULT                       environments and how many vars each has
  env-studio diff VAULT ENV_A ENV_B [options] compare two environments, exit 1 if they differ
      --keys            only compare which keys exist (values may differ)
      --ignore A,B      keys to leave out
      --show-values     print the values too (careful in CI logs)
  env-studio pull VAULT ENV [-o FILE] [--branch B]
                                              resolved vars as a .env file (stdout by default)
  env-studio push VAULT ENV FILE [--dry-run] [--prune]
                                              set ENV from a .env file; --prune also deletes
                                              keys that aren't in the file
  env-studio run VAULT ENV [--branch B] -- CMD [ARGS...]
                                              run CMD with the resolved vars, nothing hits disk

VAULT is a name or id. Uses ONECLAW_API_KEY (or the key saved with 'remember me'),
ONECLAW_BASE_URL overrides the API url. Exit codes: 0 ok, 1 differences (diff), 2 error.";

const WITH_VALUE: [&str; 5] = ["-o", "--output", "--branch", "--ignore", "--base-url"];

fn flag(args: &[String], names: &[&str]) -> Option<String> {
    args.iter().position(|a| names.contains(&a.as_str())).and_then(|i| args.get(i + 1).cloned())
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn positional(args: &[String]) -> Vec<String> {
    let mut out = vec![];
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
        } else if WITH_VALUE.contains(&a.as_str()) {
            skip = true;
        } else if !a.starts_with('-') || a == "-" {
            out.push(a.clone());
        }
    }
    out
}

fn fail(e: &str) -> i32 {
    eprintln!("env-studio: {e}");
    2
}

pub fn client(s: &Settings) -> Result<Client, String> {
    let key = std::env::var("ONECLAW_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| (!s.api_key.is_empty()).then(|| s.api_key.clone()))
        .ok_or("no api key: set ONECLAW_API_KEY or use 'remember me' in the app")?;
    let kind = if key.trim().starts_with("ocv_") { KeyKind::Agent } else { KeyKind::User };
    let mut c = Client::new(Credentials { base_url: s.base_url(), kind, api_key: key.trim().to_string() });
    c.login()?;
    Ok(c)
}

/// login + vault lookup, returns (client, vault id, vault name)
fn open(s: &Settings, vault: &str) -> Result<(Client, String, String), String> {
    let mut c = client(s)?;
    let vaults = c.vaults()?;
    let v = find_vault(&vaults, vault).ok_or_else(|| {
        format!("no vault '{vault}' (have: {})", vaults.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", "))
    })?;
    Ok((c, v.id.clone(), v.name.clone()))
}

fn need_env(snap: &Snapshot, env: &str) -> Result<(), String> {
    if snap.index(env).is_some() {
        Ok(())
    } else {
        Err(format!("no environment '{env}' in this vault (have: {})", snap.envs.join(", ")))
    }
}

fn mask(v: &str) -> String {
    if v.is_empty() { "(empty)".into() } else { format!("•••• ({} chars)", v.chars().count()) }
}

pub fn run(args: &[String]) -> Option<i32> {
    let cmd = args.get(1)?.as_str();
    let rest = &args[2..];
    let s = Settings::load();
    let r = match cmd {
        "-h" | "--help" | "help" => {
            println!("{HELP}");
            Ok(0)
        }
        "vaults" => vaults(&s),
        "envs" => envs_cmd(&s, rest),
        "diff" => diff(&s, rest),
        "pull" => pull(&s, rest),
        "push" => push(&s, rest),
        "run" => run_cmd(&s, rest),
        _ if cmd.starts_with('-') || !cfg!(feature = "gui") => {
            eprintln!("{HELP}");
            Ok(2)
        }
        _ => return None,
    };
    Some(r.unwrap_or_else(|e| fail(&e)))
}

fn vaults(s: &Settings) -> Result<i32, String> {
    let mut c = client(s)?;
    for v in c.vaults()? {
        println!("{:<24} {}", v.name, v.id);
    }
    Ok(0)
}

fn envs_cmd(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let p = positional(rest);
    let [vault] = p.as_slice() else { return Err("usage: env-studio envs VAULT".into()) };
    let (mut c, id, _) = open(s, vault)?;
    let snap = c.snapshot(&id)?;
    for e in &snap.envs {
        let v = snap.view(e);
        let shared = v.values().filter(|x| x.shared).count();
        println!("{:<16} {:>3} vars{}", e, v.len(), if shared > 0 { format!("  ({shared} shared)") } else { String::new() });
    }
    Ok(0)
}

fn diff(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let p = positional(rest);
    let [vault, a, b] = p.as_slice() else { return Err("usage: env-studio diff VAULT ENV_A ENV_B".into()) };
    let ignore: Vec<String> = flag(rest, &["--ignore"]).map(|i| i.split(',').map(|k| k.trim().to_string()).collect()).unwrap_or_default();
    let keys_only = has(rest, "--keys");
    let show = has(rest, "--show-values");
    let (mut c, id, name) = open(s, vault)?;
    // resolve = what a process in that environment would really get
    let get = |c: &mut Client, e: &str| -> Result<envs::Vars, String> {
        let mut v = c.resolve(&id, e, None)?.vars;
        v.retain(|k, _| !ignore.contains(k));
        Ok(v)
    };
    let (va, vb) = (get(&mut c, a)?, get(&mut c, b)?);
    let changes: Vec<Change> = envs::diff(&va, &vb).into_iter().filter(|ch| !(keys_only && matches!(ch, Change::Update { .. }))).collect();
    if changes.is_empty() {
        eprintln!("{name}: {a} and {b} match ({} keys{})", va.len(), if keys_only { ", keys only" } else { "" });
        return Ok(0);
    }
    let w = changes.iter().map(|c| c.key().len()).max().unwrap_or(0);
    for ch in &changes {
        let what = match ch {
            Change::Add { new, .. } => format!("only in {b}{}", if show { format!(": {new}") } else { String::new() }),
            Change::Remove { old, .. } => format!("only in {a}{}", if show { format!(": {old}") } else { String::new() }),
            Change::Update { old, new, .. } => {
                if show {
                    format!("differs: {old}  vs  {new}")
                } else {
                    "differs".into()
                }
            }
        };
        println!("{} {:<w$}  {what}", ch.sign(), ch.key());
    }
    eprintln!("{name}: {} difference{} between {a} and {b}", changes.len(), if changes.len() == 1 { "" } else { "s" });
    Ok(1)
}

fn pull(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let p = positional(rest);
    let [vault, env] = p.as_slice() else { return Err("usage: env-studio pull VAULT ENV [-o FILE]".into()) };
    let (mut c, id, name) = open(s, vault)?;
    let branch = flag(rest, &["--branch"]);
    let r = c.resolve(&id, env, branch.as_deref())?;
    let text = envs::render_dotenv(&r.vars, &format!("{name} / {env} from 1Claw ({})", chrono::Local::now().format("%Y-%m-%d %H:%M")));
    match flag(rest, &["-o", "--output"]) {
        Some(out) if out != "-" => {
            config::write_private(std::path::Path::new(&out), &text).map_err(|e| format!("{out}: {e}"))?;
            eprintln!("wrote {} vars to {out} (0600). It has plain-text secrets in it, keep it out of git.", r.vars.len());
        }
        _ => {
            if std::io::stdout().is_terminal() {
                eprintln!("(printing secrets to the terminal, use -o FILE or `env-studio run` instead)");
            }
            print!("{text}");
        }
    }
    Ok(0)
}

fn push(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let p = positional(rest);
    let [vault, env, file] = p.as_slice() else { return Err("usage: env-studio push VAULT ENV FILE [--dry-run]".into()) };
    let text = if file == "-" {
        std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?
    } else {
        std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?
    };
    let parsed = envs::parse_dotenv(&text);
    for (line, e) in &parsed.errors {
        eprintln!("{file}:{line}: {e} (skipped)");
    }
    let (mut c, id, name) = open(s, vault)?;
    let snap = c.snapshot(&id)?;
    need_env(&snap, env)?;
    let changes = envs::import_view(&snap.view(env), &parsed.vars, has(rest, "--prune"));
    if changes.is_empty() {
        eprintln!("{name}/{env} already matches {file}");
        return Ok(0);
    }
    let w = changes.iter().map(|c| c.key().len()).max().unwrap_or(0);
    for ch in &changes {
        let note = match ch {
            Change::Add { new, .. } => format!("add {}", mask(new)),
            Change::Update { .. } => "update".into(),
            Change::Remove { .. } => "delete".into(),
        };
        println!("{} {:<w$}  {note}", ch.sign(), ch.key());
    }
    let ops = envs::plan(&snap.records(), env, &changes);
    if has(rest, "--dry-run") {
        eprintln!("dry run: {} change{} ({} API calls) not applied to {name}/{env}", changes.len(), if changes.len() == 1 { "" } else { "s" }, ops.len());
        return Ok(0);
    }
    let n = c.apply(&id, &ops)?;
    eprintln!("applied {} change{} to {name}/{env} ({n} API calls)", changes.len(), if changes.len() == 1 { "" } else { "s" });
    Ok(0)
}

fn run_cmd(s: &Settings, rest: &[String]) -> Result<i32, String> {
    let Some(dd) = rest.iter().position(|a| a == "--") else { return Err("usage: env-studio run VAULT ENV -- CMD [ARGS...]".into()) };
    let (ours, theirs) = (&rest[..dd], &rest[dd + 1..]);
    let p = positional(ours);
    let [vault, env] = p.as_slice() else { return Err("usage: env-studio run VAULT ENV -- CMD [ARGS...]".into()) };
    let Some((prog, args)) = theirs.split_first() else { return Err("nothing to run after --".into()) };
    let (mut c, id, _) = open(s, vault)?;
    let r = c.resolve(&id, env, flag(ours, &["--branch"]).as_deref())?;
    let status = std::process::Command::new(prog)
        .args(args)
        .envs(&r.vars)
        .status()
        .map_err(|e| format!("{prog}: {e}"))?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positionals_skip_flag_values() {
        let a: Vec<String> = ["shop", "-o", ".env", "dev", "--keys", "--ignore", "A,B", "prod"].map(String::from).to_vec();
        assert_eq!(positional(&a), ["shop", "dev", "prod"]);
        assert_eq!(flag(&a, &["-o", "--output"]).as_deref(), Some(".env"));
    }
}
