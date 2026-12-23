//! The models the Code screen's dsh has: the patch's first layer. One provider per place a model
//! runs (this computer, a company, another endpoint), each with the protocol it speaks, and dsh's
//! default model. No key is in the patch, nor in dsh's environment: LocalLM's gate puts it on each
//! request LocalLM allowed ([`Key`], `gate.mjs`), and dsh gets a stand-in ([`NO_KEY`]).
//!
//! What a model takes comes from dsh's own catalog where it has the model; a newer one is described
//! here (`vendor::Model`).
use super::{API_KEY_ENV, base_url, yaml_str};
use crate::effort::Effort;
use crate::store::ModelProfile;
use crate::vendor::{Think, Vendor};
use serde_json::{Map, Value, json};

/// dsh's provider for the local model, and for the only endpoint when it's another's.
pub const LOCAL: &str = "llamacpp";

/// What dsh is told the key is, by the name in [`NO_KEY_ENV`]. It looks like OpenAI's: pi-ai takes
/// any other for a ChatGPT sign-in.
pub const NO_KEY: &str = "sk-kept-by-locallm";
pub const NO_KEY_ENV: &str = "LOCALLM_NO_KEY";

/// The header that carries a model's API key, and the only address it goes to.
#[derive(Clone, PartialEq, Eq)]
pub struct Key {
    base: String,
    header: &'static str,
    /// `None`: Glimmer's, read from its file for each request.
    value: Option<String>,
}

impl Key {
    /// `None` for a profile with no key.
    fn of(p: &ModelProfile) -> Option<Key> {
        if p.is_glimmer() {
            return Some(Key { base: base_url(p), header: "authorization", value: None });
        }
        let k = p.api_key.trim();
        let (header, value) = if p.company() == Some(Vendor::Anthropic) { ("x-api-key", k.to_string()) } else { ("authorization", format!("Bearer {k}")) };
        (!k.is_empty()).then(|| Key { base: base_url(p), header, value: Some(value) })
    }

    /// As the gate's plugin takes it.
    pub fn for_gate(&self) -> Value {
        let value = self.value.clone().unwrap_or_else(|| format!("Bearer {}", crate::glimmer::key().unwrap_or_default()));
        json!({"base": self.base, "header": self.header, "value": value})
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Key({}, not shown)", self.base)
    }
}

/// The name of the model dsh's log calls `provider` and `model`, and who gets what it reads.
pub fn named(routes: &[Route], provider: &str, model: &str) -> Option<(String, Option<String>)> {
    let r = routes.iter().find(|r| r.provider == provider && r.model == model).or_else(|| {
        // (logged under a provider's older name: the model's own is enough if only one has it)
        let mut same = routes.iter().filter(|r| r.model == model);
        same.next().filter(|_| same.next().is_none())
    })?;
    Some((r.name.clone(), r.goes_to.clone()))
}

/// A model dsh can be told to use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    /// The profile's id (`ModelProfile::id`).
    pub profile: String,
    pub provider: String,
    pub model: String,
    pub name: String,
    /// Who gets what the model reads; `None`: it runs on this computer.
    pub goes_to: Option<String>,
    pub context: u64,
    /// LocalLM started its server: it has the local model's four Think levels.
    pub local: bool,
    /// What it takes, for a company's model.
    pub facts: Option<crate::vendor::Model>,
    pub key: Option<Key>,
    /// The preset its pictures are held to (`crate::pictures`), for Glimmer.
    pub pictures: Option<crate::glimmer::Preset>,
}

impl Route {
    /// dsh's name for the Think level the user picked, as this model has it; `None`: it has none.
    pub fn effort(&self, e: Effort) -> Option<String> {
        match &self.facts {
            Some(m) => m.level(e).map(|l| m.wire(l).to_string()),
            None => self.local.then(|| e.key().to_string()),
        }
    }
}

/// The routes of `profs`, in order (one each). `n_ctx`: the local model's context.
pub fn routes(profs: &[&ModelProfile], n_ctx: u64) -> Vec<Route> {
    let first_local = profs.iter().find(|p| !p.is_remote).map(|p| p.id.as_str());
    let local = first_local.is_some();
    let others = profs.iter().filter(|p| p.is_remote && p.company().is_none()).count();
    profs
        .iter()
        .map(|p| {
            let facts = p.facts();
            Route {
                profile: p.id.clone(),
                provider: match p.company() {
                    Some(v) => v.key().into(),
                    None if first_local == Some(p.id.as_str()) || (!p.is_remote && p.id.is_empty()) || (!local && others == 1) => LOCAL.into(),
                    None => format!("endpoint-{}", p.id),
                },
                model: p.api_model_id().into(),
                name: p.name.clone(),
                goes_to: p.goes_to(),
                local: !p.is_remote,
                context: match &facts {
                    Some(m) => m.context,
                    None if p.is_remote && profs.len() > 1 => p.default_ctx.max(4096),
                    None => n_ctx,
                },
                facts,
                key: Key::of(p),
                pictures: p.picture_preset(),
            }
        })
        .collect()
}

/// The patch layer for `profs` (the first is dsh's default). `gated`: for the Code screen's dsh,
/// whose keys come through the gate; the launcher button's reads its key from its environment.
pub fn layer(profs: &[&ModelProfile], n_ctx: u64, gated: bool) -> String {
    let routes = routes(profs, n_ctx);
    let mut out = "- id: llm-pi-ai\n  config:\n    providers:\n".to_string();
    let mut done: Vec<&str> = Vec::new();
    for (p, r) in profs.iter().zip(&routes) {
        if done.contains(&r.provider.as_str()) {
            continue;
        }
        done.push(&r.provider);
        match p.company() {
            Some(v) => {
                let mine: Vec<&Route> = routes.iter().filter(|q| q.provider == r.provider).collect();
                out.push_str(&format!("      {}: {}\n", r.provider, company(v, p, &mine, gated)));
            }
            None => out.push_str(&endpoint(p, r, gated)),
        }
    }
    let first = &routes[0];
    out.push_str(&format!("\n- id: agent-default-model\n  config:\n    provider: {}\n    model: {}\n", yaml_str(&first.provider), yaml_str(&first.model)));
    out
}

/// The local model, or an endpoint that speaks OpenAI's chat completions.
fn endpoint(p: &ModelProfile, r: &Route, gated: bool) -> String {
    // the local model's own Think levels, sent as Chat sends them (`reasoning_effort` none, low,
    // high, max; Basalt reads max as xhigh), High unless a session picks another; a remote server
    // gets none of it, as in Chat
    let (mut route, levels) = if p.is_remote {
        (String::new(), "")
    } else if p.is_glimmer() {
        // (its own words for them; it has no "off")
        ("        reasoning: \"high\"\n".into(), "            reasoningEfforts:\n              off: \"low\"\n              low: \"low\"\n              high: \"high\"\n              max: \"xhigh\"\n")
    } else {
        ("        reasoning: \"high\"\n".into(), "            reasoningEfforts:\n              off: \"none\"\n              low: \"low\"\n              high: \"high\"\n              max: \"max\"\n")
    };
    // (dsh makes pictures smaller itself, the same way each time)
    if let Some(p) = r.pictures {
        route.push_str(&format!("        requestImagePixelBudget: {}\n", p.picture_pixels()));
    }
    // no key: dsh wants one all the same, and gets "local" from its environment
    let key = if gated && r.key.is_some() { NO_KEY_ENV } else { API_KEY_ENV };
    format!(
        "      {}:\n        displayName: {}\n        baseURL: {}\n        api: \"openai-completions\"\n        apiKeyEnv: {}\n{route}        models:\n          - id: {}\n            name: {}\n            contextWindow: {}\n            maxTokens: 16384\n            input: [\"text\", \"image\"]\n{levels}",
        r.provider,
        yaml_str(&format!("LocalLM ({})", p.name)),
        yaml_str(&base_url(p)),
        yaml_str(key),
        yaml_str(&r.model),
        yaml_str(&p.name),
        r.context,
    )
}

/// A company: its protocol and address, and the models in use (JSON, which is YAML).
fn company(v: Vendor, p: &ModelProfile, routes: &[&Route], gated: bool) -> Value {
    let mut seen = Vec::new();
    let mut models = Vec::new();
    for r in routes {
        let Some(m) = r.facts.as_ref().filter(|m| !seen.contains(&m.id)) else { continue };
        seen.push(m.id.clone());
        let mut o = Map::new();
        o.insert("id".into(), json!(m.id));
        o.insert("name".into(), json!(m.name));
        if !m.in_dsh {
            o.insert("contextWindow".into(), json!(m.context));
            o.insert("maxTokens".into(), json!(m.max_out));
            o.insert("input".into(), if m.pictures { json!(["text", "image"]) } else { json!(["text"]) });
            let off = if v == Vendor::OpenAI { "none" } else { "off" };
            let levels: Map<String, Value> = m.levels.iter().map(|l| (m.wire(*l).to_string(), json!(if *l == Effort::Off { off } else { m.wire(*l) }))).collect();
            o.insert("reasoningEfforts".into(), if levels.is_empty() { json!(false) } else { Value::Object(levels) });
            let compat = match v {
                Vendor::Anthropic => {
                    let mut c = json!({"forceAdaptiveThinking": m.think == Think::Adaptive, "supportsTemperature": m.sampling});
                    if m.changes {
                        for k in ["supportsMidConvoSystemMessages", "supportsMidConvoToolChanges", "supportsStrictTools"] {
                            c[k] = json!(true);
                        }
                    }
                    c
                }
                Vendor::DeepSeek => json!({"supportsStore": false, "maxTokensField": "max_tokens", "requiresReasoningContentOnAssistantMessages": true, "thinkingFormat": "deepseek"}),
                _ => json!({}),
            };
            o.insert("compat".into(), compat);
        }
        if v == Vendor::Anthropic {
            // each request carries the whole conversation: Anthropic keeps no thread of it between
            // requests (pi-ai would use them on the company's own address only, so no test sees it)
            o.entry("compat").or_insert_with(|| json!({}))["supportsMessageThreads"] = json!(false);
        }
        models.push(Value::Object(o));
    }
    json!({
        "displayName": v.name(),
        "api": v.protocol(),
        "baseURL": p.address(),
        "apiKeyEnv": if gated { NO_KEY_ENV.into() } else { crate::keys::name_of(p) },
        "models": models,
    })
}

/// Which model Plan and Build use, by profile id, as the screen worked it out
/// (`code_models::CodeModels::answer`). Unset only for an app without a choice of models.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picks {
    pub plan: Option<String>,
    pub build: Option<String>,
}

impl Picks {
    /// The model `mode` works with. An error when the one picked isn't among those dsh was given:
    /// another never takes its place. Unset, it's the only one there is; with more, that's an error
    /// too: which one the screen shows can't be told from here.
    pub fn route<'a>(&self, routes: &'a [Route], mode: crate::agent::ApprovalMode) -> Result<&'a Route, String> {
        let id = if mode == crate::agent::ApprovalMode::Plan { &self.plan } else { &self.build };
        match id {
            None => match routes {
                [one] => Ok(one),
                [] => Err("No model is set up for the coding agent.".into()),
                _ => Err("Which model to use isn't settled yet, so nothing was sent. Try again in a moment.".into()),
            },
            Some(id) => routes.iter().find(|r| r.profile == *id).ok_or_else(|| {
                let what = if mode == crate::agent::ApprovalMode::Plan { "Plan" } else { "Build" };
                format!("The model picked for {what} isn't there any more. Pick another one.")
            }),
        }
    }
}

/// A request dsh is about to send to a model.
pub struct Request<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    /// `session-title`, `compaction`, or empty for the conversation itself.
    pub purpose: &'a str,
    /// It's the session on screen itself, not a subagent of it.
    pub own: bool,
}

/// Whether the request may go: only to the model of the mode the session is in now, and to one
/// elsewhere only if the user sent it something in this session, or it wrote the last answer
/// (`agreed`): a turn the agent starts by itself (a background command ended, a subagent's result)
/// never takes the conversation somewhere new. Two others
/// may: a request to a model on this computer that isn't the conversation's own next step, and the
/// summary made while the model changes, by the model that wrote the conversation so far
/// (`answered`: it has read all of it already). A step dsh had prepared for the model before is
/// refused, and gate.mjs takes it again with the one in use now.
pub fn may_send(q: &Request, routes: &[Route], want: Option<&Route>, agreed: bool, answered: Option<&(String, String)>) -> Result<(), String> {
    let is = |r: &Route| r.provider == q.provider && r.model == q.model;
    let same = |r: Option<&(String, String)>| r.is_some_and(|(p, m)| p == q.provider && m == q.model);
    if let Some(w) = want.filter(|w| is(w)) {
        return match &w.goes_to {
            Some(who) if !agreed && !same(answered) => {
                Err(format!("The agent wanted to go on by itself, but the model is {} now. Nothing was sent to {who}. Send a message to go on with it.", w.name))
            }
            _ => Ok(()),
        };
    }
    let to = routes.iter().find(|r| is(r));
    let here = to.is_some_and(|r| r.goes_to.is_none());
    if here && (!q.own || !q.purpose.is_empty()) {
        return Ok(());
    }
    if q.purpose == "compaction" && q.own && agreed && same(answered) {
        return Ok(());
    }
    let name = to.map_or(q.model, |r| r.name.as_str());
    Err(match (want, to.and_then(|r| r.goes_to.as_deref())) {
        (Some(w), Some(who)) => format!("LocalLM didn't send this to {who}: the model in use now is {}, not {name}.", w.name),
        (Some(w), None) => format!("LocalLM stopped this request: the model in use now is {}, not {name}.", w.name),
        (None, _) => format!("LocalLM stopped this request to {name}: no model is picked for this mode."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::ApprovalMode;

    #[test]
    fn glimmer_has_its_own_levels_and_no_key_in_the_patch() {
        let g = ModelProfile { id: "glimmer".into(), ..crate::glimmer::profile() };
        let q = ModelProfile { id: "qwen".into(), name: "Qwen4".into(), use_script: true, ..Default::default() };
        let r = routes(&[&g], 262_144);
        assert_eq!((r.len(), r[0].model.as_str(), r[0].context, r[0].local), (1, "honkware-uncensored-sc", 262_144, true));
        assert!(r[0].key.is_some() && format!("{r:?}").contains("not shown"));
        let text = endpoint(&g, &r[0], true);
        assert!(text.contains("http://127.0.0.1:8099/v1") && text.contains("contextWindow: 262144") && text.contains(NO_KEY_ENV), "{text}");
        assert!(text.contains("off: \"low\"") && text.contains("max: \"xhigh\"") && !text.contains("none"), "{text}");
        // its pictures' limit, by the preset
        assert!(text.contains("\n        requestImagePixelBudget: 1764000\n"), "{text}");
        let low = ModelProfile { preset: "low".into(), ..g.clone() };
        assert!(endpoint(&low, &routes(&[&low], 1)[0], true).contains("requestImagePixelBudget: 2940000\n"));
        // the one in use has nothing of it
        let text = endpoint(&q, &routes(&[&q], 131_072)[0], true);
        assert!(!text.contains("requestImage"), "{text}");
        assert!(text.contains("off: \"none\"") && !text.contains(NO_KEY_ENV), "{text}");
    }

    #[test]
    fn only_the_modes_model_gets_a_request() {
        let r = |id: &str, provider: &str, goes: Option<&str>| Route { profile: id.into(), provider: provider.into(), model: "m".into(), name: id.into(), goes_to: goes.map(Into::into), context: 1, local: false, facts: None, key: None, pictures: None };
        let routes = [r("local", "llamacpp", None), r("claude", "anthropic", Some("Anthropic")), r("gpt", "openai", Some("OpenAI"))];
        let picks = Picks { plan: Some("claude".into()), build: Some("local".into()) };
        assert_eq!(picks.route(&routes, ApprovalMode::Plan).unwrap().profile, "claude");
        for m in [ApprovalMode::Ask, ApprovalMode::Review, ApprovalMode::Turbo] {
            assert_eq!(picks.route(&routes, m).unwrap().profile, "local");
        }
        assert!(Picks { plan: None, build: Some("gone".into()) }.route(&routes, ApprovalMode::Ask).is_err());
        // unset is no answer when there's more than one
        assert!(Picks::default().route(&routes, ApprovalMode::Ask).is_err() && Picks::default().route(&[], ApprovalMode::Ask).is_err());
        assert_eq!(Picks::default().route(&routes[..1], ApprovalMode::Plan).unwrap().profile, "local");

        let claude = ("anthropic".to_string(), "m".to_string());
        let here = ("llamacpp".to_string(), "m".to_string());
        let may = |provider: &str, purpose: &str, own: bool, want: usize, answered: Option<&(String, String)>| {
            may_send(&Request { provider, model: "m", purpose, own }, &routes, Some(&routes[want]), true, answered).is_ok()
        };
        // Build on the local model: nothing goes to a company, whatever asks
        for purpose in ["", "session-title", "compaction"] {
            for own in [true, false] {
                assert!(may("llamacpp", purpose, own, 0, None));
                assert!(!may("anthropic", purpose, own, 0, Some(&here)), "{purpose} {own}");
                assert!(!may("openai", purpose, own, 0, Some(&claude)));
            }
        }
        // but the summary of what Claude wrote, before the local model has answered
        assert!(may("anthropic", "compaction", true, 0, Some(&claude)));
        assert!(!may("anthropic", "", true, 0, Some(&claude)));
        // Plan on Claude: a subagent already running here may go on; the conversation may not stay here
        assert!(may("llamacpp", "", false, 1, None) && !may("llamacpp", "", true, 1, None));
        assert!(!may("llamacpp", "", true, 1, Some(&here)));

        // the agent goes on by itself after the model changed: to this computer, or to the company
        // that wrote the last answer, never to another
        let alone = |want: usize, provider: &str, purpose: &str, answered| {
            may_send(&Request { provider, model: "m", purpose, own: true }, &routes, Some(&routes[want]), false, answered)
        };
        assert!(alone(0, "llamacpp", "", Some(&claude)).is_ok() && alone(1, "anthropic", "", Some(&claude)).is_ok());
        for (want, provider, answered) in [(1, "anthropic", Some(&here)), (1, "anthropic", None), (2, "openai", Some(&claude))] {
            assert!(alone(want, provider, "", answered).unwrap_err().contains("Send a message"));
        }
        assert!(alone(0, "anthropic", "compaction", Some(&claude)).is_err());
    }
}
