// Small blocking client for the 1Claw bits env-studio needs: vaults, vault
// environments, env vars, resolve and org shared vars.
#![allow(dead_code)]

use crate::envs::{self, Op, Rec, View};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const DEFAULT_BASE_URL: &str = "https://api.1claw.co";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum KeyKind {
    User,
    Agent,
}

#[derive(Clone, Debug)]
pub struct Credentials {
    pub base_url: String,
    pub kind: KeyKind,
    pub api_key: String,
}

#[derive(Deserialize, Debug, Clone)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Vault {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Environment {
    #[serde(default)]
    pub id: String,
    pub slug: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_builtin: bool,
    #[serde(default)]
    pub copied_from: Option<String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct EnvVar {
    #[serde(default)]
    pub id: String,
    pub key: String,
    #[serde(default)]
    pub environments: Vec<String>,
    #[serde(default)]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub sensitive: bool,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct OrgEnvVar {
    #[serde(default)]
    pub id: String,
    pub key: String,
    #[serde(default)]
    pub environments: Vec<String>,
    #[serde(default)]
    pub sensitive: bool,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub linked_vaults: Vec<String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
pub struct Resolved {
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    #[serde(default)]
    pub sources: BTreeMap<String, String>,
    #[serde(default)]
    pub environment: String,
    #[serde(default)]
    pub git_branch: Option<String>,
    #[serde(default)]
    pub resolved_at: String,
}

impl Resolved {
    /// key -> (value, source)
    pub fn with_sources(&self) -> BTreeMap<String, (String, String)> {
        self.vars
            .iter()
            .map(|(k, v)| (k.clone(), (v.clone(), self.sources.get(k).cloned().unwrap_or_else(|| "vault".into()))))
            .collect()
    }
}

pub struct Client {
    http: reqwest::blocking::Client,
    creds: Credentials,
    token: Option<(String, Instant)>,
}

impl Client {
    pub fn new(creds: Credentials) -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("env-studio/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        Self { http, creds, token: None }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.creds.base_url.trim_end_matches('/'), path)
    }

    pub fn login(&mut self) -> Result<(), String> {
        let endpoint = match self.creds.kind {
            KeyKind::User => "/v1/auth/api-key-token",
            KeyKind::Agent => "/v1/auth/agent-token",
        };
        let resp = self
            .http
            .post(self.url(endpoint))
            .json(&json!({ "api_key": self.creds.api_key }))
            .send()
            .map_err(|e| format!("network error: {e}"))?;
        let tok: TokenResponse = read_json(resp)?;
        let ttl = tok.expires_in.unwrap_or(900).saturating_sub(30).max(30);
        self.token = Some((tok.access_token, Instant::now() + Duration::from_secs(ttl)));
        Ok(())
    }

    fn bearer(&mut self) -> Result<String, String> {
        match &self.token {
            Some((t, exp)) if Instant::now() < *exp => Ok(t.clone()),
            _ => {
                self.login()?;
                Ok(self.token.as_ref().unwrap().0.clone())
            }
        }
    }

    fn send(&mut self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<reqwest::blocking::Response, String> {
        for attempt in 0..2 {
            let token = self.bearer()?;
            let mut req = self.http.request(method.clone(), self.url(path)).bearer_auth(token);
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = req.send().map_err(|e| format!("network error: {e}"))?;
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                self.token = None;
                continue;
            }
            return Ok(resp);
        }
        unreachable!()
    }

    fn get<T: for<'de> Deserialize<'de>>(&mut self, path: &str) -> Result<T, String> {
        let r = self.send(reqwest::Method::GET, path, None)?;
        read_json(r)
    }

    fn call(&mut self, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<(), String> {
        let r = self.send(method, path, body)?;
        check(r).map(|_| ())
    }

    pub fn vaults(&mut self) -> Result<Vec<Vault>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            vaults: Vec<Vault>,
        }
        Ok(self.get::<R>("/v1/vaults")?.vaults)
    }

    pub fn environments(&mut self, vault: &str) -> Result<Vec<Environment>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            environments: Vec<Environment>,
        }
        Ok(self.get::<R>(&format!("/v1/vaults/{}/environments", enc(vault)))?.environments)
    }

    pub fn create_environment(&mut self, vault: &str, slug: &str, description: &str, copy_from: Option<&str>) -> Result<Environment, String> {
        let mut body = json!({ "slug": slug });
        if !description.trim().is_empty() {
            body["description"] = json!(description.trim());
        }
        if let Some(c) = copy_from {
            body["copy_from"] = json!(c);
        }
        let r = self.send(reqwest::Method::POST, &format!("/v1/vaults/{}/environments", enc(vault)), Some(&body))?;
        read_json(r)
    }

    pub fn delete_environment(&mut self, vault: &str, slug: &str) -> Result<(), String> {
        self.call(reqwest::Method::DELETE, &format!("/v1/vaults/{}/environments/{}", enc(vault), enc(slug)), None)
    }

    pub fn env_vars(&mut self, vault: &str, env: Option<&str>) -> Result<Vec<EnvVar>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            env_vars: Vec<EnvVar>,
        }
        let q = env.map(|e| format!("?environment={}", enc(e))).unwrap_or_default();
        Ok(self.get::<R>(&format!("/v1/vaults/{}/env-vars{q}", enc(vault)))?.env_vars)
    }

    pub fn env_var(&mut self, vault: &str, key: &str, env: &str) -> Result<EnvVar, String> {
        self.get(&format!("/v1/vaults/{}/env-vars/{}?environment={}", enc(vault), enc(key), enc(env)))
    }

    pub fn create_env_var(&mut self, vault: &str, key: &str, value: &str, envs: &[String], sensitive: bool) -> Result<(), String> {
        let body = json!({ "key": key, "value": value, "environments": envs, "sensitive": sensitive });
        self.call(reqwest::Method::POST, &format!("/v1/vaults/{}/env-vars", enc(vault)), Some(&body))
    }

    pub fn update_env_var(&mut self, vault: &str, key: &str, env: &str, body: Value) -> Result<(), String> {
        self.call(reqwest::Method::PATCH, &format!("/v1/vaults/{}/env-vars/{}?environment={}", enc(vault), enc(key), enc(env)), Some(&body))
    }

    pub fn delete_env_var(&mut self, vault: &str, key: &str, env: &str) -> Result<(), String> {
        self.call(reqwest::Method::DELETE, &format!("/v1/vaults/{}/env-vars/{}?environment={}", enc(vault), enc(key), enc(env)), None)
    }

    pub fn resolve(&mut self, vault: &str, env: &str, branch: Option<&str>) -> Result<Resolved, String> {
        let b = branch.filter(|b| !b.trim().is_empty()).map(|b| format!("&git_branch={}", enc(b.trim()))).unwrap_or_default();
        self.get(&format!("/v1/vaults/{}/env-vars/resolve?environment={}{b}", enc(vault), enc(env)))
    }

    pub fn org_env_vars(&mut self) -> Result<Vec<OrgEnvVar>, String> {
        #[derive(Deserialize)]
        struct R {
            #[serde(default)]
            env_vars: Vec<OrgEnvVar>,
        }
        Ok(self.get::<R>("/v1/org/env-vars")?.env_vars)
    }

    pub fn link(&mut self, org_var: &str, vault: &str) -> Result<(), String> {
        self.call(reqwest::Method::POST, &format!("/v1/org/env-vars/{}/link", enc(org_var)), Some(&json!({ "vault_id": vault })))
    }

    pub fn unlink(&mut self, org_var: &str, vault: &str) -> Result<(), String> {
        self.call(reqwest::Method::DELETE, &format!("/v1/org/env-vars/{}/links/{}", enc(org_var), enc(vault)), None)
    }

    /// run a plan from envs::plan in order, stops at the first failure
    pub fn apply(&mut self, vault: &str, ops: &[Op]) -> Result<usize, String> {
        for (i, op) in ops.iter().enumerate() {
            let r = match op {
                Op::Create { key, value, envs, sensitive } => self.create_env_var(vault, key, value, envs, *sensitive),
                Op::SetValue { key, env, value } => self.update_env_var(vault, key, env, json!({ "value": value })),
                Op::SetEnvs { key, env, envs } => self.update_env_var(vault, key, env, json!({ "environments": envs })),
                Op::Delete { key, env } => self.delete_env_var(vault, key, env),
            };
            r.map_err(|e| format!("{} (after {i} of {} changes): {e}", op.describe(), ops.len()))?;
        }
        Ok(ops.len())
    }

    /// everything about one vault: its environments (ordered), raw records and
    /// what each environment resolves to
    pub fn snapshot(&mut self, vault: &str) -> Result<Snapshot, String> {
        let env_meta = self.environments(vault)?;
        let mut envs: Vec<String> = env_meta.iter().map(|e| e.slug.clone()).collect();
        envs::order_envs(&mut envs);
        let vars = self.env_vars(vault, None)?;
        let mut resolved = vec![];
        for e in &envs {
            // a failed resolve shouldn't hide the whole vault, values just stay unknown
            resolved.push(self.resolve(vault, e, None).unwrap_or_default());
        }
        Ok(Snapshot { vault: vault.to_string(), envs, env_meta, vars, resolved })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub vault: String,
    pub envs: Vec<String>,
    pub env_meta: Vec<Environment>,
    pub vars: Vec<EnvVar>,
    pub resolved: Vec<Resolved>,
}

impl Snapshot {
    /// records without branch overrides, in the shape envs.rs wants
    pub fn records(&self) -> Vec<Rec> {
        self.vars
            .iter()
            .filter(|v| v.git_branch.as_deref().is_none_or(str::is_empty))
            .map(|v| Rec { key: v.key.clone(), envs: v.environments.clone(), value: v.value.clone(), sensitive: v.sensitive })
            .collect()
    }

    pub fn index(&self, env: &str) -> Option<usize> {
        self.envs.iter().position(|e| e == env)
    }

    pub fn view(&self, env: &str) -> View {
        let res = self.index(env).and_then(|i| self.resolved.get(i)).map(|r| r.with_sources()).unwrap_or_default();
        envs::env_view(&self.records(), env, &res)
    }

    pub fn views(&self) -> Vec<View> {
        self.envs.iter().map(|e| self.view(e)).collect()
    }

    pub fn builtin(&self, env: &str) -> bool {
        self.env_meta.iter().find(|e| e.slug == env).map(|e| e.is_builtin).unwrap_or(false) || envs::BUILTIN.contains(&env)
    }

    pub fn meta(&self, env: &str) -> Option<&Environment> {
        self.env_meta.iter().find(|e| e.slug == env)
    }

    /// records holding `key` in `env` (normally one)
    pub fn record(&self, key: &str, env: &str) -> Option<&EnvVar> {
        self.vars
            .iter()
            .find(|v| v.key == key && v.git_branch.as_deref().is_none_or(str::is_empty) && v.environments.iter().any(|e| e == env))
    }

    pub fn branch_overrides(&self) -> usize {
        self.vars.iter().filter(|v| v.git_branch.as_deref().is_some_and(|b| !b.is_empty())).count()
    }
}

/// vault by name or id
pub fn find_vault<'a>(vaults: &'a [Vault], want: &str) -> Option<&'a Vault> {
    vaults.iter().find(|v| v.id == want).or_else(|| vaults.iter().find(|v| v.name.eq_ignore_ascii_case(want)))
}

fn enc(s: &str) -> String {
    urlencoding::encode(s).into_owned()
}

fn check(resp: reqwest::blocking::Response) -> Result<reqwest::blocking::Response, String> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let text = resp.text().unwrap_or_default();
    let msg = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| {
            ["detail", "title", "error", "message"]
                .iter()
                .find_map(|k| v.get(*k).and_then(|m| m.as_str().map(str::to_string)))
        })
        .unwrap_or_else(|| text.chars().take(200).collect());
    Err(format!("{} {}", status.as_u16(), msg).trim().to_string())
}

fn read_json<T: for<'de> Deserialize<'de>>(resp: reqwest::blocking::Response) -> Result<T, String> {
    check(resp)?.json::<T>().map_err(|e| format!("bad response: {e}"))
}
