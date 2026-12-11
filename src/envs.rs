// The pure part: .env parsing/writing, diffs between environments, turning a
// diff into API calls, and the matrix the GUI draws. No network in here.
// (the matrix bits are only used by the gui build)
#![cfg_attr(not(feature = "gui"), allow(dead_code))]

use std::collections::{BTreeMap, BTreeSet};

pub type Vars = BTreeMap<String, String>;

pub const BUILTIN: [&str; 3] = ["development", "preview", "production"];

/// 1Claw keys: uppercase letters, digits and underscore, 1-256 chars
pub fn valid_key(k: &str) -> bool {
    !k.is_empty() && k.len() <= 256 && k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// custom environment slugs: lowercase alphanumeric + hyphens, 2-30 chars
pub fn valid_slug(s: &str) -> bool {
    (2..=30).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !s.starts_with('-')
}

/// guess for new keys when we don't know better
pub fn looks_secret(key: &str) -> bool {
    ["SECRET", "TOKEN", "PASSWORD", "PASS", "KEY", "PRIVATE", "DSN", "CREDENTIAL"].iter().any(|w| key.contains(w))
}

/// dev first, prod last, custom ones in between - the order a change travels
pub fn order_envs(slugs: &mut [String]) {
    fn rank(s: &str) -> u8 {
        match s {
            "development" | "dev" => 0,
            "preview" => 1,
            "production" | "prod" => 3,
            _ => 2,
        }
    }
    slugs.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.cmp(b)));
}

// ---------- .env files ----------

#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    pub vars: Vars,
    /// (line number, message)
    pub errors: Vec<(usize, String)>,
}

/// Parses the usual .env dialect: `KEY=value`, optional `export `, # comments,
/// single quotes (literal), double quotes (\n \t \" \\ escapes, may span lines),
/// and ` # comment` after an unquoted value. Later keys win.
pub fn parse_dotenv(text: &str) -> Parsed {
    let mut out = Parsed::default();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let no = i + 1;
        let line = lines[i].trim_start_matches('\u{feff}').trim();
        i += 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
        let Some((k, rest)) = line.split_once('=') else {
            out.errors.push((no, "no '=' on this line".into()));
            continue;
        };
        let key = k.trim().to_string();
        if !valid_key(&key) {
            out.errors.push((no, format!("{key}: keys must be A-Z, 0-9 and _")));
            continue;
        }
        let rest = rest.trim_start();
        let value = if let Some(body) = rest.strip_prefix('"') {
            // may continue on the next lines until the closing quote
            let mut buf = body.to_string();
            loop {
                if let Some(end) = closing_quote(&buf) {
                    break Some(unescape(&buf[..end]));
                }
                if i >= lines.len() {
                    break None;
                }
                buf.push('\n');
                buf.push_str(lines[i]);
                i += 1;
            }
        } else if let Some(body) = rest.strip_prefix('\'') {
            body.find('\'').map(|end| body[..end].to_string())
        } else {
            let v = match rest.find(" #") {
                Some(p) => &rest[..p],
                None => rest,
            };
            Some(v.trim_end().to_string())
        };
        match value {
            Some(v) => {
                out.vars.insert(key, v);
            }
            None => out.errors.push((no, format!("{key}: missing closing quote"))),
        }
    }
    out
}

fn closing_quote(s: &str) -> Option<usize> {
    let mut esc = false;
    for (i, c) in s.char_indices() {
        match c {
            _ if esc => esc = false,
            '\\' => esc = true,
            '"' => return Some(i),
            _ => {}
        }
    }
    None
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

/// one `KEY=value` line, quoted only when it has to be
pub fn dotenv_line(key: &str, value: &str) -> String {
    let plain = !value.is_empty()
        && value.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '#' | '\\' | '$' | '`'));
    if plain {
        return format!("{key}={value}");
    }
    let mut q = String::with_capacity(value.len() + 2);
    for c in value.chars() {
        match c {
            '\n' => q.push_str("\\n"),
            '\r' => q.push_str("\\r"),
            '\t' => q.push_str("\\t"),
            '"' => q.push_str("\\\""),
            '\\' => q.push_str("\\\\"),
            _ => q.push(c),
        }
    }
    format!("{key}=\"{q}\"")
}

pub fn render_dotenv(vars: &Vars, header: &str) -> String {
    let mut s = String::new();
    for l in header.lines() {
        s.push_str("# ");
        s.push_str(l);
        s.push('\n');
    }
    for (k, v) in vars {
        s.push_str(&dotenv_line(k, v));
        s.push('\n');
    }
    s
}

// ---------- diffs ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Add { key: String, new: String },
    Update { key: String, old: String, new: String },
    Remove { key: String, old: String },
}

impl Change {
    pub fn key(&self) -> &str {
        match self {
            Change::Add { key, .. } | Change::Update { key, .. } | Change::Remove { key, .. } => key,
        }
    }
    pub fn sign(&self) -> char {
        match self {
            Change::Add { .. } => '+',
            Change::Update { .. } => '~',
            Change::Remove { .. } => '-',
        }
    }
}

/// what has to happen to `current` to make it look like `wanted`
pub fn diff(current: &Vars, wanted: &Vars) -> Vec<Change> {
    let keys: BTreeSet<&String> = current.keys().chain(wanted.keys()).collect();
    keys.into_iter()
        .filter_map(|k| match (current.get(k), wanted.get(k)) {
            (None, Some(n)) => Some(Change::Add { key: k.clone(), new: n.clone() }),
            (Some(o), None) => Some(Change::Remove { key: k.clone(), old: o.clone() }),
            (Some(o), Some(n)) if o != n => Some(Change::Update { key: k.clone(), old: o.clone(), new: n.clone() }),
            _ => None,
        })
        .collect()
}

/// copy `keys` from one environment onto another. Keys the source doesn't
/// have are skipped, never deleted from the target.
pub fn promote(source: &Vars, target: &Vars, keys: &[String]) -> Vec<Change> {
    let wanted: Vars = keys.iter().filter_map(|k| source.get(k).map(|v| (k.clone(), v.clone()))).collect();
    let current: Vars = keys.iter().filter_map(|k| target.get(k).map(|v| (k.clone(), v.clone()))).collect();
    diff(&current, &wanted).into_iter().filter(|c| !matches!(c, Change::Remove { .. })).collect()
}

/// .env file onto an environment; with `prune` keys missing from the file go away
pub fn import(current: &Vars, file: &Vars, prune: bool) -> Vec<Change> {
    diff(current, file).into_iter().filter(|c| prune || !matches!(c, Change::Remove { .. })).collect()
}

/// like import, but against a whole environment view: shared org vars count
/// as present (so a pulled file pushes back clean) and are never pruned, they
/// don't belong to the vault
pub fn import_view(view: &View, file: &Vars, prune: bool) -> Vec<Change> {
    import(&values(view), file, prune)
        .into_iter()
        .filter(|c| !(matches!(c, Change::Remove { .. }) && view.get(c.key()).is_some_and(|e| e.shared)))
        .collect()
}

// ---------- turning changes into API calls ----------

/// one vault env var record (git branch overrides are left out before this)
#[derive(Debug, Clone, PartialEq)]
pub struct Rec {
    pub key: String,
    pub envs: Vec<String>,
    pub value: Option<String>,
    pub sensitive: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// POST /env-vars
    Create { key: String, value: String, envs: Vec<String>, sensitive: bool },
    /// PATCH /env-vars/{key}?environment=env {value}
    SetValue { key: String, env: String, value: String },
    /// PATCH /env-vars/{key}?environment=env {environments}
    SetEnvs { key: String, env: String, envs: Vec<String> },
    /// DELETE /env-vars/{key}?environment=env
    Delete { key: String, env: String },
}

impl Op {
    pub fn describe(&self) -> String {
        match self {
            Op::Create { key, envs, .. } => format!("create {key} in {}", envs.join(", ")),
            Op::SetValue { key, env, .. } => format!("update {key} in {env}"),
            Op::SetEnvs { key, env, envs } => format!("detach {key} ({env} record now covers {})", envs.join(", ")),
            Op::Delete { key, env } => format!("delete {key} from {env}"),
        }
    }
}

/// A 1Claw env var record can cover several environments with one value.
/// Changing it for just one of them means splitting it: take `env` out of the
/// shared record, then give `env` its own record. Same for removing.
pub fn plan(records: &[Rec], env: &str, changes: &[Change]) -> Vec<Op> {
    let mut ops = vec![];
    for c in changes {
        let key = c.key();
        let rec = records.iter().find(|r| r.key == key && r.envs.iter().any(|e| e == env));
        let sensitive = rec
            .or_else(|| records.iter().find(|r| r.key == key))
            .map(|r| r.sensitive)
            .unwrap_or_else(|| looks_secret(key));
        let others = |r: &Rec| r.envs.iter().filter(|e| *e != env).cloned().collect::<Vec<_>>();
        match (c, rec) {
            (Change::Add { new, .. } | Change::Update { new, .. }, None) => {
                ops.push(Op::Create { key: key.into(), value: new.clone(), envs: vec![env.into()], sensitive });
            }
            (Change::Add { new, .. } | Change::Update { new, .. }, Some(r)) => {
                if r.envs.len() == 1 {
                    ops.push(Op::SetValue { key: key.into(), env: env.into(), value: new.clone() });
                } else {
                    ops.push(Op::SetEnvs { key: key.into(), env: env.into(), envs: others(r) });
                    ops.push(Op::Create { key: key.into(), value: new.clone(), envs: vec![env.into()], sensitive });
                }
            }
            (Change::Remove { .. }, None) => {}
            (Change::Remove { .. }, Some(r)) => {
                if r.envs.len() == 1 {
                    ops.push(Op::Delete { key: key.into(), env: env.into() });
                } else {
                    ops.push(Op::SetEnvs { key: key.into(), env: env.into(), envs: others(r) });
                }
            }
        }
    }
    ops
}

// ---------- the matrix ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// None = sensitive and we couldn't read it
    pub value: Option<String>,
    pub shared: bool,
}

pub type View = BTreeMap<String, Entry>;

/// what one environment holds: vault records + whatever resolve says, where
/// `resolved` is (key -> (value, source)) from GET .../env-vars/resolve
pub fn env_view(records: &[Rec], env: &str, resolved: &BTreeMap<String, (String, String)>) -> View {
    let mut v = View::new();
    for r in records.iter().filter(|r| r.envs.iter().any(|e| e == env)) {
        let value = r.value.clone().or_else(|| resolved.get(&r.key).filter(|(_, s)| s != "shared").map(|(v, _)| v.clone()));
        v.insert(r.key.clone(), Entry { value, shared: false });
    }
    for (k, (val, src)) in resolved {
        if src == "shared" && !v.contains_key(k) {
            v.insert(k.clone(), Entry { value: Some(val.clone()), shared: true });
        }
    }
    v
}

pub fn values(view: &View) -> Vars {
    view.iter().filter_map(|(k, e)| e.value.clone().map(|v| (k.clone(), v))).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub entry: Entry,
    /// cells with the same value share a group, numbered left to right
    pub group: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub cells: Vec<Option<Cell>>,
    pub missing: usize,
    pub groups: usize,
    pub shared: bool,
}

impl Row {
    pub fn drift(&self) -> bool {
        self.groups > 1 || self.missing > 0
    }
}

pub fn matrix(views: &[View]) -> Vec<Row> {
    let keys: BTreeSet<&String> = views.iter().flat_map(|v| v.keys()).collect();
    keys.into_iter()
        .map(|k| {
            let mut seen: Vec<&str> = vec![];
            let mut cells = vec![];
            for v in views {
                cells.push(v.get(k).map(|e| {
                    let group = e.value.as_deref().map(|val| match seen.iter().position(|s| *s == val) {
                        Some(i) => i,
                        None => {
                            seen.push(val);
                            seen.len() - 1
                        }
                    });
                    Cell { entry: e.clone(), group }
                }));
            }
            Row {
                key: k.clone(),
                missing: cells.iter().filter(|c| c.is_none()).count(),
                groups: seen.len(),
                shared: cells.iter().flatten().any(|c| c.entry.shared),
                cells,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(p: &[(&str, &str)]) -> Vars {
        p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn rec(key: &str, envs: &[&str], value: Option<&str>) -> Rec {
        Rec { key: key.into(), envs: envs.iter().map(|s| s.to_string()).collect(), value: value.map(Into::into), sensitive: false }
    }

    #[test]
    fn keys_and_slugs() {
        assert!(valid_key("DATABASE_URL"));
        assert!(valid_key("S3_BUCKET"));
        assert!(!valid_key("database_url"));
        assert!(!valid_key("A-B"));
        assert!(!valid_key(""));
        assert!(valid_slug("staging"));
        assert!(valid_slug("qa-2"));
        assert!(!valid_slug("x"));
        assert!(!valid_slug("Staging"));
        assert!(!valid_slug("-qa"));
    }

    #[test]
    fn env_order() {
        let mut e: Vec<String> = ["production", "staging", "development", "preview", "qa"].map(String::from).to_vec();
        order_envs(&mut e);
        assert_eq!(e, ["development", "preview", "qa", "staging", "production"]);
    }

    #[test]
    fn parses_dotenv() {
        let p = parse_dotenv(
            "# comment\n\nexport A=1\nB = two words # trailing\nC='single # kept'\nD=\"line\\nbreak \\\"q\\\"\"\nE=\"multi\nline\"\nlower=x\nnope\nF=\nA=again\n",
        );
        assert_eq!(p.vars["A"], "again");
        assert_eq!(p.vars["B"], "two words");
        assert_eq!(p.vars["C"], "single # kept");
        assert_eq!(p.vars["D"], "line\nbreak \"q\"");
        assert_eq!(p.vars["E"], "multi\nline");
        assert_eq!(p.vars["F"], "");
        assert_eq!(p.errors.len(), 2);
        assert_eq!(p.errors[0].0, 9);
        assert_eq!(p.errors[1].0, 10);
    }

    #[test]
    fn unclosed_quote_is_an_error() {
        let p = parse_dotenv("A=\"open\nB=1\n");
        assert!(p.vars.is_empty());
        assert_eq!(p.errors.len(), 1);
    }

    #[test]
    fn dotenv_round_trip() {
        let v = vars(&[("PLAIN", "abc123"), ("SPACES", "a b"), ("TRICKY", "q\"uo\\te\nnl #x $HOME"), ("EMPTY", "")]);
        let text = render_dotenv(&v, "env-studio export");
        assert!(text.starts_with("# env-studio export\n"));
        assert!(text.contains("PLAIN=abc123\n"));
        let back = parse_dotenv(&text);
        assert!(back.errors.is_empty());
        assert_eq!(back.vars, v);
    }

    #[test]
    fn diff_and_promote() {
        let staging = vars(&[("A", "1"), ("B", "new"), ("C", "3")]);
        let prod = vars(&[("B", "old"), ("C", "3"), ("D", "4")]);
        let d = diff(&prod, &staging);
        assert_eq!(
            d,
            vec![
                Change::Add { key: "A".into(), new: "1".into() },
                Change::Update { key: "B".into(), old: "old".into(), new: "new".into() },
                Change::Remove { key: "D".into(), old: "4".into() },
            ]
        );
        let keys: Vec<String> = ["A", "B", "C", "D"].map(String::from).to_vec();
        let p = promote(&staging, &prod, &keys);
        assert_eq!(p.len(), 2, "same value is a no-op, missing in source is skipped");
        assert!(p.iter().all(|c| !matches!(c, Change::Remove { .. })));
        assert_eq!(import(&prod, &staging, false).len(), 2);
        assert_eq!(import(&prod, &staging, true).len(), 3);
    }

    #[test]
    fn plan_splits_shared_records() {
        let recs = vec![
            rec("LOG_LEVEL", &["development", "preview", "production"], Some("info")),
            rec("API_URL", &["production"], Some("https://api")),
            rec("OLD", &["production", "staging"], Some("x")),
        ];
        let changes = vec![
            Change::Update { key: "LOG_LEVEL".into(), old: "info".into(), new: "warn".into() },
            Change::Update { key: "API_URL".into(), old: "https://api".into(), new: "https://api2".into() },
            Change::Add { key: "STRIPE_SECRET_KEY".into(), new: "sk".into() },
            Change::Remove { key: "OLD".into(), old: "x".into() },
        ];
        let ops = plan(&recs, "production", &changes);
        assert_eq!(
            ops,
            vec![
                Op::SetEnvs { key: "LOG_LEVEL".into(), env: "production".into(), envs: vec!["development".into(), "preview".into()] },
                Op::Create { key: "LOG_LEVEL".into(), value: "warn".into(), envs: vec!["production".into()], sensitive: false },
                Op::SetValue { key: "API_URL".into(), env: "production".into(), value: "https://api2".into() },
                Op::Create { key: "STRIPE_SECRET_KEY".into(), value: "sk".into(), envs: vec!["production".into()], sensitive: true },
                Op::SetEnvs { key: "OLD".into(), env: "production".into(), envs: vec!["staging".into()] },
            ]
        );
        assert_eq!(plan(&recs, "staging", &[Change::Remove { key: "OLD".into(), old: "x".into() }]).len(), 1);
        assert_eq!(
            plan(&[rec("ONLY", &["staging"], None)], "staging", &[Change::Remove { key: "ONLY".into(), old: String::new() }]),
            vec![Op::Delete { key: "ONLY".into(), env: "staging".into() }]
        );
    }

    #[test]
    fn views_and_matrix() {
        let recs = vec![
            rec("DB", &["development"], Some("dev-db")),
            rec("DB", &["production"], None), // sensitive, value comes from resolve
            rec("PORT", &["development", "production"], Some("8080")),
        ];
        let mut res = BTreeMap::new();
        res.insert("DB".to_string(), ("prod-db".to_string(), "vault".to_string()));
        res.insert("PORT".to_string(), ("8080".to_string(), "vault".to_string()));
        res.insert("SENTRY_DSN".to_string(), ("https://sentry".to_string(), "shared".to_string()));
        let dev = env_view(&recs, "development", &BTreeMap::new());
        let prod = env_view(&recs, "production", &res);
        assert_eq!(prod["DB"].value.as_deref(), Some("prod-db"));
        assert!(prod["SENTRY_DSN"].shared);
        let m = matrix(&[dev, prod]);
        assert_eq!(m.len(), 3);
        let db = &m[0];
        assert_eq!((db.key.as_str(), db.groups, db.missing), ("DB", 2, 0));
        assert!(db.drift());
        let port = &m[1];
        assert!(!port.drift());
        assert_eq!(port.cells[1].as_ref().unwrap().group, Some(0));
        let sentry = &m[2];
        assert!(sentry.shared && sentry.missing == 1);
        assert_eq!(values(&env_view(&recs, "production", &res)).len(), 3);
    }

    #[test]
    fn import_keeps_shared_vars() {
        let mut res = BTreeMap::new();
        res.insert("SENTRY_DSN".to_string(), ("https://sentry".to_string(), "shared".to_string()));
        let view = env_view(&[rec("A", &["production"], Some("1"))], "production", &res);
        // a pulled file goes back with no changes
        assert!(import_view(&view, &vars(&[("A", "1"), ("SENTRY_DSN", "https://sentry")]), true).is_empty());
        // prune never touches the shared one
        assert_eq!(import_view(&view, &vars(&[]), true), vec![Change::Remove { key: "A".into(), old: "1".into() }]);
        // a different value becomes a vault override
        assert_eq!(import_view(&view, &vars(&[("A", "1"), ("SENTRY_DSN", "x")]), false).len(), 1);
    }
}
