//! dsh's own settings that the Code screen offers. dsh keeps them on its Plugins page, which
//! LLM Panel's privacy layer hides. They are read and written the way dsh's own pages do,
//! through its settings controller: `settings/describe` reads every section at once, and
//! `settings/mutate` changes one section. A write sends the revision the section was read at;
//! dsh refuses a stale one (`SaveError::Conflict`), so the caller reads again.
//!
//! A value has three layers: dsh's defaults, the profile's bundles (together the "default", what
//! Reset goes back to), and the user's own layer, which dsh keeps in the profile's
//! `cordis.patch.yml` (`<DSH_HOME>/profiles/web/cordis.patch.yml`). A value is "changed" when the
//! user's layer sets it. dsh offers only "volatile" fields, which it takes without reloading the
//! plugin, and marks every one `applies: live`: a change counts from the next step, command or
//! subagent on, with no restart.
//!
//! Every call blocks on dsh's HTTP API: run them off the UI thread.
use super::client::{inner, CallError, Client};
use serde_json::{json, Map, Value};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);
/// JavaScript's `Number.MAX_SAFE_INTEGER`: dsh's schema writes it as the most a count may be,
/// which means no limit.
const SAFE_MAX: f64 = 9_007_199_254_740_991.0;

/// A group of settings, one dsh plugin's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// How the agent runs one step's tool calls (`agent-loop`).
    AgentLoop,
    /// How deep and how wide delegation goes (`subagent`).
    Subagents,
    /// The subagents' default model and the models agents may choose
    /// (`subagent-model-selection-settings`).
    SubagentModels,
    /// The command tool's limits (`bash-sandbox`, or `pwsh-sandbox` where dsh serves it: Windows,
    /// whose commands run in PowerShell). dsh's own page calls it Shell.
    Shell,
    /// The web fetch and search providers (`web`).
    Web,
}

impl Section {
    pub const ALL: [Section; 5] = [Section::AgentLoop, Section::Subagents, Section::SubagentModels, Section::Shell, Section::Web];

    /// dsh's ids for the plugin entry, the one to use first if dsh serves both (as dsh's own
    /// page picks them).
    pub fn ids(self) -> &'static [&'static str] {
        match self {
            Section::AgentLoop => &["agent-loop"],
            Section::Subagents => &["subagent"],
            Section::SubagentModels => &["subagent-model-selection-settings"],
            Section::Shell => &["pwsh-sandbox", "bash-sandbox"],
            Section::Web => &["web"],
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Section::AgentLoop => "Agent loop",
            Section::Subagents => "Subagents",
            Section::SubagentModels => "Subagent models",
            Section::Shell => "Commands",
            Section::Web => "Web",
        }
    }
}

/// What a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A whole number, within `Setting::min` and `Setting::max`.
    Whole,
    /// On or off.
    Flag,
    /// One of dsh's registered providers (`providers`); none clears it.
    Provider(Capability),
    /// A model route, `{"provider", "model"}` (`models`); none means the parent agent's model.
    Model,
    /// A list of model routes.
    Models,
}

/// What a web provider does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Search,
    Fetch,
}

/// One setting the Code screen offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub section: Section,
    /// The field's name in dsh's section.
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub kind: Kind,
    /// "ms" or "bytes", for a number.
    pub unit: Option<&'static str>,
}

/// The settings the Code screen offers, in the page's order.
pub const FIELDS: &[Field] = &[
    Field {
        section: Section::AgentLoop,
        key: "maxParallelToolCalls",
        label: "Tool calls at once",
        hint: "How many of one step's tool calls may run at the same time, among those that are safe to run together (reading, searching, fetching).",
        kind: Kind::Whole,
        unit: None,
    },
    Field {
        section: Section::Subagents,
        key: "maxDepth",
        label: "Subagent depth",
        hint: "How many levels of subagents an agent may start. 0 turns subagents off; 1 lets only the main agent start them.",
        kind: Kind::Whole,
        unit: None,
    },
    Field {
        section: Section::Subagents,
        key: "maxActiveSubagents",
        label: "Subagents at once",
        hint: "How many subagents may run at the same time under one main agent, all levels together. Starting one more is refused until one ends.",
        kind: Kind::Whole,
        unit: None,
    },
    Field {
        section: Section::SubagentModels,
        key: "defaultModel",
        label: "Subagents' model",
        hint: "The model a subagent gets when the agent doesn't choose one.",
        kind: Kind::Model,
        unit: None,
    },
    Field {
        section: Section::SubagentModels,
        key: "enabled",
        label: "Agents choose subagents' models",
        hint: "Lets an agent choose a model for each subagent it starts, from the models below.",
        kind: Kind::Flag,
        unit: None,
    },
    Field {
        section: Section::SubagentModels,
        key: "allowedModels",
        label: "Models agents may choose",
        hint: "The models an agent may give a subagent while the switch above is on. At least one.",
        kind: Kind::Models,
        unit: None,
    },
    Field {
        section: Section::Shell,
        key: "timeoutMs",
        label: "Command time limit",
        hint: "How long a command may run before the agent stops waiting for it. The command isn't stopped: it moves to the background, where it shows in the Running list.",
        kind: Kind::Whole,
        unit: Some("ms"),
    },
    Field {
        section: Section::Shell,
        key: "maxOutputBytes",
        label: "Output kept per stream",
        hint: "How much of a command's output, and of its errors, is kept in memory. The rest goes to a temporary file, not lost.",
        kind: Kind::Whole,
        unit: Some("bytes"),
    },
    Field {
        section: Section::Web,
        key: "fetchProvider",
        label: "Fetch provider",
        hint: "What fetches a web page for the agent. It's always LocalLM, directly from this computer, with long pages in parts. DeepSeek's are off.",
        kind: Kind::Provider(Capability::Fetch),
        unit: None,
    },
    Field {
        section: Section::Web,
        key: "searchProvider",
        label: "Search provider",
        hint: "What searches the web for the agent. It's always LocalLM, which asks the service set up under General, Web search. DeepSeek's search providers are off.",
        kind: Kind::Provider(Capability::Search),
        unit: None,
    },
];

/// The field `key` of `section`.
pub fn field(section: Section, key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.section == section && f.key == key)
}

/// One setting as dsh has it now.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub field: &'static Field,
    /// What dsh uses now (`Null`: not set).
    pub value: Value,
    /// What Reset goes back to: dsh's value without the user's layer (`Null`: not set).
    pub default: Value,
    /// Whether the user's layer sets it.
    pub changed: bool,
    /// dsh's limits for a number.
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// One section as dsh has it now.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionState {
    pub section: Section,
    /// dsh's id for it (`Section::ids`).
    pub ns: String,
    /// Whether dsh runs the plugin. A section it doesn't run can't be changed.
    pub served: bool,
    /// The revision it was read at: give it back to `save` and `reset`.
    pub revision: u64,
    pub settings: Vec<Setting>,
}

impl SectionState {
    pub fn get(&self, key: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.field.key == key)
    }

    /// The section from dsh's view of it (`SettingsNamespaceView`), or a section dsh doesn't run.
    pub fn from_view(section: Section, view: Option<&Value>) -> SectionState {
        let fields = FIELDS.iter().filter(|f| f.section == section);
        let Some(v) = view else {
            let settings =
                fields.map(|field| Setting { field, value: Value::Null, default: Value::Null, changed: false, min: None, max: None }).collect();
            let ns = section.ids().last().copied().unwrap_or_default().to_string();
            return SectionState { section, ns, served: false, revision: 0, settings };
        };
        let ns = v.get("ns").and_then(Value::as_str).unwrap_or_default().to_string();
        let user = v.get("user").and_then(Value::as_object);
        let settings = fields
            .map(|field| {
                let meta = field_meta(&v["schema"], field.key);
                let limit = |k: &str| meta.get(k).and_then(Value::as_f64).filter(|n| n.abs() < SAFE_MAX);
                let value = v.get("value").and_then(|x| x.get(field.key)).cloned().unwrap_or(Value::Null);
                let default = v
                    .get("base")
                    .and_then(|b| b.get(field.key))
                    .or_else(|| meta.get("default"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let mut s = Setting {
                    field,
                    value,
                    default,
                    changed: user.is_some_and(|u| u.contains_key(field.key)),
                    min: limit("min"),
                    max: limit("max"),
                };
                // the limits dsh checks when it uses the value, beyond its schema's
                if field.section == Section::Shell {
                    s.min = Some(s.min.unwrap_or(1.0).max(1.0));
                    if field.key == "timeoutMs" {
                        // a longer limit is cut to the section's own maximum when a command runs
                        s.max = v.get("value").and_then(|x| x.get("maxTimeoutMs")).and_then(Value::as_f64).or(s.max);
                    }
                }
                s
            })
            .collect();
        SectionState { section, ns, served: true, revision: v.get("revision").and_then(Value::as_u64).unwrap_or(0), settings }
    }
}

/// The schema's facts about one field (`{default, min, max, step}`): a schemastery envelope,
/// `{uid, refs: {id: {type, meta, dict}}}`, whose root is an object.
fn field_meta(schema: &Value, key: &str) -> Map<String, Value> {
    let refs = &schema["refs"];
    let at = |id: &Value| -> Value {
        match id {
            Value::Number(n) => refs[n.to_string()].clone(),
            Value::String(s) => refs[s.as_str()].clone(),
            _ => Value::Null,
        }
    };
    let root = at(&schema["uid"]);
    let node = at(&root["dict"][key]);
    node.get("meta").and_then(Value::as_object).cloned().unwrap_or_default()
}

/// The sections the Code screen offers, as dsh has them now.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Whether dsh takes changes at all (a profile can be read-only).
    pub writable: bool,
    pub sections: Vec<SectionState>,
}

impl Settings {
    /// Reads them all (`settings/describe`).
    pub fn read(client: &Client) -> Result<Settings, CallError> {
        let all = inner(client.call("settings/describe", json!({}), WAIT)?)?;
        Ok(Settings::from_describe(&all))
    }

    /// From a `settings/describe` answer.
    pub fn from_describe(all: &Value) -> Settings {
        let views = all.get("namespaces").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        let view = |id: &str| views.iter().find(|v| v.get("ns").and_then(Value::as_str) == Some(id));
        let sections = Section::ALL.iter().map(|&s| SectionState::from_view(s, s.ids().iter().find_map(|id| view(id)))).collect();
        Settings { writable: all.get("writable").and_then(Value::as_bool).unwrap_or(false), sections }
    }

    pub fn section(&self, section: Section) -> &SectionState {
        self.sections.iter().find(|s| s.section == section).expect("every section is read")
    }

    pub fn get(&self, section: Section, key: &str) -> Option<&Setting> {
        self.section(section).get(key)
    }
}

/// Why a change didn't land.
#[derive(Clone, Debug, PartialEq)]
pub enum SaveError {
    /// Not a value this setting can take: the message says what it can.
    Invalid(String),
    /// The section changed since it was read (elsewhere, or by another save): read it again.
    Conflict,
    /// dsh refused it (its schema, a read-only profile, a plugin it doesn't run).
    Refused(String),
    /// dsh couldn't be asked.
    Failed(CallError),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Invalid(m) | SaveError::Refused(m) => f.write_str(m),
            SaveError::Conflict => f.write_str("These settings changed elsewhere. Read them again, then try again."),
            SaveError::Failed(e) => write!(f, "dsh couldn't be asked: {e}"),
        }
    }
}

fn refused(e: CallError) -> SaveError {
    match e.code.as_str() {
        "settings/conflict" => SaveError::Conflict,
        c if c.starts_with("settings/") || c.starts_with("gateway/") => SaveError::Refused(e.message),
        _ => SaveError::Failed(e),
    }
}

/// What the web section can choose from (`web/listProviders`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Providers {
    pub search: Vec<Provider>,
    pub fetch: Vec<Provider>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Provider {
    pub id: String,
    /// dsh's name for it, else its id.
    pub title: String,
}

impl Providers {
    pub fn read(client: &Client) -> Result<Providers, CallError> {
        Ok(Providers::from_value(&inner(client.call("web/listProviders", json!({}), WAIT)?)?))
    }

    pub fn from_value(v: &Value) -> Providers {
        let list = |k: &str| {
            v.get(k)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    let id = p.get("id")?.as_str()?.to_string();
                    let title = p.get("title").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| provider_name(&id));
                    Some(Provider { id, title })
                })
                .collect()
        };
        Providers { search: list("search"), fetch: list("fetch") }
    }

    pub fn of(&self, c: Capability) -> &[Provider] {
        match c {
            Capability::Search => &self.search,
            Capability::Fetch => &self.fetch,
        }
    }
}

/// dsh's page's names for its own providers.
fn provider_name(id: &str) -> String {
    match id {
        "http" => "Direct fetch".into(),
        super::gate::SEARCH => "LocalLM web search".into(),
        "deepseek-fetch-api" => "DeepSeek Fetch API".into(),
        "deepseek-search-api" => "DeepSeek Search API".into(),
        "deepseek-official" => "DeepSeek server-side search".into(),
        other => other.into(),
    }
}

/// A model a subagent can be given (`models/catalog`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelChoice {
    pub provider: String,
    pub model: String,
    /// The model's own name, as dsh's catalog gives it ("Qwen4 35B Unbound": LLM Panel's model
    /// layer names it as the profile names it); its id when it has none. The list shows it, with
    /// `model` beside it.
    pub name: String,
    /// The provider's name ("LLM Panel (Qwen4 35B Unbound)"); its id when it has none.
    pub provider_name: String,
}

impl ModelChoice {
    pub fn route(&self) -> Value {
        json!({"provider": self.provider, "model": self.model})
    }

    /// Every model dsh's providers list now.
    pub fn read(client: &Client) -> Result<Vec<ModelChoice>, CallError> {
        Ok(ModelChoice::from_catalog(&inner(client.call("models/catalog", json!({}), WAIT)?)?))
    }

    pub fn from_catalog(v: &Value) -> Vec<ModelChoice> {
        let mut out = Vec::new();
        for g in v.get("groups").and_then(Value::as_array).into_iter().flatten() {
            let Some(provider) = g.get("id").and_then(Value::as_str) else { continue };
            let group = g.get("name").and_then(Value::as_str).unwrap_or(provider);
            for m in g.get("models").and_then(Value::as_array).into_iter().flatten() {
                let Some(model) = m.get("id").and_then(Value::as_str) else { continue };
                let name = m.get("name").and_then(Value::as_str).unwrap_or(model);
                out.push(ModelChoice { provider: provider.into(), model: model.into(), name: name.into(), provider_name: group.into() });
            }
        }
        out
    }
}

/// Checks `value` for `setting` as dsh would, before it's sent: the same rules as dsh's own pages
/// and its schema, plus the limits dsh checks when it uses the value (a command's time limit and
/// output must be above 0, and a longer time limit than the section's maximum is cut to it).
/// `providers` and `models` are what `Providers::read` and `ModelChoice::read` gave, if read.
pub fn check(setting: &Setting, value: &Value, providers: Option<&Providers>, models: Option<&[ModelChoice]>) -> Result<Value, String> {
    let f = setting.field;
    match f.kind {
        Kind::Whole => {
            let n = value
                .as_f64()
                .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                .ok_or_else(|| format!("{} must be a whole number.", f.label))?;
            let range = match (setting.min, setting.max) {
                (Some(lo), Some(hi)) => format!("from {} to {}", lo, hi),
                (Some(lo), None) => format!("of {} or more", lo),
                (None, Some(hi)) => format!("up to {}", hi),
                (None, None) => String::new(),
            };
            let whole = n.is_finite() && n.fract() == 0.0 && n.abs() < SAFE_MAX;
            let fits = setting.min.is_none_or(|lo| n >= lo) && setting.max.is_none_or(|hi| n <= hi);
            if !whole || !fits {
                let unit = f.unit.map(|u| format!(" ({u})")).unwrap_or_default();
                return Err(format!("{}{unit} must be a whole number {range}.", f.label).replace("  ", " ").replace(" .", "."));
            }
            Ok(json!(n as i64))
        }
        Kind::Flag => value.as_bool().map(Value::Bool).ok_or_else(|| format!("{} is on or off.", f.label)),
        Kind::Provider(c) => {
            let id = value.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| format!("Choose a {}.", f.label.to_lowercase()))?;
            if let Some(p) = providers
                && !p.of(c).iter().any(|x| x.id == id)
            {
                return Err(match p.of(c).len() {
                    0 => format!("No {} is installed here.", f.label.to_lowercase()),
                    _ => format!("{id} isn't installed here. Choose one of: {}.", p.of(c).iter().map(|x| x.id.as_str()).collect::<Vec<_>>().join(", ")),
                });
            }
            Ok(json!(id))
        }
        Kind::Model => route_of(value, models).map_err(|e| format!("{}: {e}", f.label)),
        Kind::Models => {
            let list = value.as_array().ok_or_else(|| format!("{} is a list of models.", f.label))?;
            let routes = list.iter().map(|r| route_of(r, models)).collect::<Result<Vec<Value>, String>>().map_err(|e| format!("{}: {e}", f.label))?;
            Ok(Value::Array(routes))
        }
    }
}

fn route_of(v: &Value, models: Option<&[ModelChoice]>) -> Result<Value, String> {
    let get = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let (Some(provider), Some(model)) = (get("provider"), get("model")) else {
        return Err("a model is a provider and a model.".into());
    };
    if let Some(m) = models
        && !m.iter().any(|c| c.provider == provider && c.model == model)
    {
        return Err(format!("{provider}/{model} isn't offered by any provider now."));
    }
    Ok(json!({"provider": provider, "model": model}))
}

/// Sends one section's edits (`settings/mutate`) and gives the section back as dsh now has it.
fn mutate(client: &Client, state: &SectionState, ops: Vec<Value>) -> Result<SectionState, SaveError> {
    let answer = client
        .call("settings/mutate", json!({"ns": state.ns, "ops": ops, "expectedRevision": state.revision}), WAIT)
        .and_then(inner)
        .map_err(refused)?;
    Ok(SectionState::from_view(state.section, Some(&answer)))
}

/// Saves `value` for `section`'s `key`, read at `revision`. A model setting given `Null` goes back
/// to none (the parent agent's model). Checks it first (`check`); pass the providers and models
/// if they were read.
pub fn save(
    client: &Client,
    state: &SectionState,
    key: &str,
    value: &Value,
    providers: Option<&Providers>,
    models: Option<&[ModelChoice]>,
) -> Result<SectionState, SaveError> {
    let setting = state.get(key).ok_or_else(|| SaveError::Invalid(format!("{} has no setting {key}.", state.section.title())))?;
    if !state.served {
        return Err(SaveError::Refused(format!("{} can't be changed: dsh isn't running its plugin.", state.section.title())));
    }
    if setting.field.kind == Kind::Model && value.is_null() {
        return mutate(client, state, vec![json!({"op": "unset", "path": [key]})]);
    }
    if state.section == Section::SubagentModels && key == "enabled" && value.as_bool() == Some(true) {
        let none = state.get("allowedModels").is_none_or(|a| a.value.as_array().is_none_or(Vec::is_empty));
        if none {
            return Err(SaveError::Invalid("Choose at least one model agents may choose first.".into()));
        }
    }
    let v = check(setting, value, providers, models).map_err(SaveError::Invalid)?;
    mutate(client, state, vec![json!({"op": "set", "path": [key], "value": v})])
}

/// Saves the subagent model choices together, as dsh's own page does: whether agents choose, the
/// models they may choose (at least one while they do), and the default (`None`: the parent
/// agent's model).
pub fn save_models(
    client: &Client,
    state: &SectionState,
    enabled: bool,
    allowed: &[Value],
    default: Option<&Value>,
    models: Option<&[ModelChoice]>,
) -> Result<SectionState, SaveError> {
    if state.section != Section::SubagentModels {
        return Err(SaveError::Invalid("Not the subagent models section.".into()));
    }
    if !state.served {
        return Err(SaveError::Refused("Subagent models can't be changed: dsh isn't running its plugin.".into()));
    }
    if enabled && allowed.is_empty() {
        return Err(SaveError::Invalid("Choose at least one model agents may choose.".into()));
    }
    let list = check(state.get("allowedModels").expect("a field"), &Value::Array(allowed.to_vec()), None, models).map_err(SaveError::Invalid)?;
    let mut ops = vec![json!({"op": "set", "path": ["enabled"], "value": enabled}), json!({"op": "set", "path": ["allowedModels"], "value": list})];
    match default {
        Some(d) => {
            let route = check(state.get("defaultModel").expect("a field"), d, None, models).map_err(SaveError::Invalid)?;
            ops.push(json!({"op": "set", "path": ["defaultModel"], "value": route}));
        }
        None => ops.push(json!({"op": "unset", "path": ["defaultModel"]})),
    }
    mutate(client, state, ops)
}

/// Puts `section`'s `key` back to its default: takes it out of the user's layer.
pub fn reset(client: &Client, state: &SectionState, key: &str) -> Result<SectionState, SaveError> {
    if state.get(key).is_none() {
        return Err(SaveError::Invalid(format!("{} has no setting {key}.", state.section.title())));
    }
    if !state.served {
        return Err(SaveError::Refused(format!("{} can't be changed: dsh isn't running its plugin.", state.section.title())));
    }
    mutate(client, state, vec![json!({"op": "unset", "path": [key]})])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trimmed from a real `settings/describe` (dsh 0.3.0-rc.2, LLM Panel's profile).
    fn describe() -> Value {
        json!({
            "writable": true,
            "hasDocument": true,
            "namespaces": [
                {"ns": "subagent", "revision": 3, "applies": "live", "autoGenerate": true, "secrets": [],
                 "schema": {"refs": {
                    "4026": {"meta": {"default": 1, "max": 9007199254740991u64, "min": 0, "step": 1}, "type": "number"},
                    "4027": {"meta": {"default": 8, "max": 9007199254740991u64, "min": 1, "step": 1}, "type": "number"},
                    "4028": {"dict": {"maxActiveSubagents": 4027, "maxDepth": 4026}, "meta": {"default": {}}, "type": "object"}},
                    "uid": 4028},
                 "value": {"maxActiveSubagents": 8, "maxDepth": 2}, "base": {"maxActiveSubagents": 8, "maxDepth": 1}, "user": {"maxDepth": 2}},
                {"ns": "bash-sandbox", "revision": 0, "applies": "live", "autoGenerate": true, "secrets": [],
                 "schema": {"refs": {
                    "4011": {"meta": {"default": 120000}, "type": "number"},
                    "4012": {"meta": {"default": 600000}, "type": "number"},
                    "4013": {"meta": {"default": 64000}, "type": "number"},
                    "4016": {"dict": {"maxOutputBytes": 4013, "maxTimeoutMs": 4012, "timeoutMs": 4011}, "meta": {"default": {}}, "type": "object"}},
                    "uid": 4016},
                 "value": {"maxOutputBytes": 64000, "maxTimeoutMs": 600000, "timeoutMs": 60000},
                 "base": {"maxOutputBytes": 64000, "maxTimeoutMs": 600000, "timeoutMs": 60000}, "user": {}},
                {"ns": "web", "revision": 0, "applies": "live", "autoGenerate": true, "secrets": [],
                 "schema": {"refs": {"4031": {"meta": {}, "type": "string"}, "4032": {"meta": {}, "type": "string"},
                    "4033": {"dict": {"fetchProvider": 4032, "searchProvider": 4031}, "meta": {"default": {}}, "type": "object"}}, "uid": 4033},
                 "value": {"fetchProvider": "http"}, "base": {"fetchProvider": "http"}, "user": {}}
            ]
        })
    }

    #[test]
    fn a_describe_answer_is_read_with_defaults_changes_and_limits() {
        let s = Settings::from_describe(&describe());
        assert!(s.writable);
        let depth = s.get(Section::Subagents, "maxDepth").unwrap();
        assert_eq!((depth.value.clone(), depth.default.clone(), depth.changed), (json!(2), json!(1), true));
        assert_eq!((depth.min, depth.max), (Some(0.0), None), "JavaScript's largest safe integer means no limit");
        assert_eq!(s.section(Section::Subagents).revision, 3);
        assert_eq!(s.section(Section::Shell).ns, "bash-sandbox");
        let wide = s.get(Section::Subagents, "maxActiveSubagents").unwrap();
        assert_eq!((wide.changed, wide.min), (false, Some(1.0)));
        // the profile's base, not the schema's default, is what Reset goes back to
        let limit = s.get(Section::Shell, "timeoutMs").unwrap();
        assert_eq!((limit.value.clone(), limit.default.clone()), (json!(60000), json!(60000)));
        assert_eq!((limit.min, limit.max), (Some(1.0), Some(600000.0)));
        assert_eq!(s.get(Section::Web, "searchProvider").unwrap().value, Value::Null);
        // a section dsh doesn't run
        let loop_ = s.section(Section::AgentLoop);
        assert!(!loop_.served);
        assert_eq!(loop_.get("maxParallelToolCalls").unwrap().value, Value::Null);
    }

    #[test]
    fn the_powershell_section_is_used_where_dsh_serves_it() {
        let mut d = describe();
        let mut pwsh = d["namespaces"][1].clone();
        pwsh["ns"] = json!("pwsh-sandbox");
        pwsh["value"]["timeoutMs"] = json!(1234);
        d["namespaces"].as_array_mut().unwrap().push(pwsh);
        let s = Settings::from_describe(&d);
        assert_eq!(s.section(Section::Shell).ns, "pwsh-sandbox");
        assert_eq!(s.get(Section::Shell, "timeoutMs").unwrap().value, json!(1234));
    }

    #[test]
    fn values_are_checked_as_dsh_would() {
        let s = Settings::from_describe(&describe());
        let depth = s.get(Section::Subagents, "maxDepth").unwrap();
        assert_eq!(check(depth, &json!(0), None, None), Ok(json!(0)));
        assert_eq!(check(depth, &json!("3"), None, None), Ok(json!(3)));
        assert!(check(depth, &json!(-1), None, None).unwrap_err().contains("whole number of 0 or more"));
        assert!(check(depth, &json!(1.5), None, None).is_err());
        assert!(check(depth, &json!("x"), None, None).is_err());
        let wide = s.get(Section::Subagents, "maxActiveSubagents").unwrap();
        assert!(check(wide, &json!(0), None, None).is_err());
        let limit = s.get(Section::Shell, "timeoutMs").unwrap();
        assert_eq!(check(limit, &json!(2000), None, None), Ok(json!(2000)));
        let over = check(limit, &json!(600001), None, None).unwrap_err();
        assert_eq!(over, "Command time limit (ms) must be a whole number from 1 to 600000.");
        assert!(check(limit, &json!(0), None, None).is_err(), "dsh refuses to run commands with a limit of 0");

        let providers = Providers::from_value(&json!({"search": [], "fetch": [{"id": "http"}]}));
        assert_eq!(providers.fetch[0].title, "Direct fetch");
        let fetch = s.get(Section::Web, "fetchProvider").unwrap();
        assert_eq!(check(fetch, &json!("http"), Some(&providers), None), Ok(json!("http")));
        assert!(check(fetch, &json!("deepseek-fetch-api"), Some(&providers), None).unwrap_err().contains("isn't installed here"));
        let search = s.get(Section::Web, "searchProvider").unwrap();
        assert_eq!(check(search, &json!("deepseek-search-api"), Some(&providers), None), Err("No search provider is installed here.".into()));

        let models = ModelChoice::from_catalog(&json!({"groups": [{"id": "llamacpp", "name": "LocalLM (Qwen4 35B Unbound)", "models": [{"id": "qwen4-unbound", "name": "Qwen4 35B Unbound"}, {"id": "bare"}]}]}));
        assert_eq!((models[0].name.as_str(), models[0].model.as_str(), models[0].provider_name.as_str()), ("Qwen4 35B Unbound", "qwen4-unbound", "LocalLM (Qwen4 35B Unbound)"));
        assert_eq!(models[1].name, "bare", "a model with no name of its own goes by its id");
        let state = SectionState::from_view(Section::SubagentModels, None);
        let default = state.get("defaultModel").unwrap();
        assert_eq!(check(default, &json!({"provider": "llamacpp", "model": "qwen4-unbound"}), None, Some(&models)), Ok(models[0].route()));
        assert!(check(default, &json!({"provider": "llamacpp", "model": "other"}), None, Some(&models)).is_err());
        assert!(check(state.get("allowedModels").unwrap(), &json!([{"provider": "x"}]), None, None).is_err());
        assert_eq!(check(state.get("enabled").unwrap(), &json!(true), None, None), Ok(json!(true)));
    }

    #[test]
    fn dsh_refusals_are_told_apart() {
        assert_eq!(refused(CallError { code: "settings/conflict".into(), message: "x".into() }), SaveError::Conflict);
        assert_eq!(refused(CallError { code: "settings/rejected".into(), message: "bad".into() }), SaveError::Refused("bad".into()));
        assert!(matches!(refused(CallError { code: "io".into(), message: "x".into() }), SaveError::Failed(_)));
    }
}
