//! The companies whose models LocalLM can use with the user's own API key, and what each model
//! takes: its context, pictures, Think levels and how a request says them. From a table
//! (`vendor/models.txt`), else from what the company's own list said when the model was picked
//! (`ModelProfile::facts`), else from its family's rule.
pub mod api;

use crate::effort::Effort;
use crate::store::ModelProfile;
use serde::{Deserialize, Serialize};

/// Who runs a profile's model. `Other`: any endpoint that speaks OpenAI's chat completions (and
/// every local profile), as before there were vendors.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    DeepSeek,
    OpenAI,
    Anthropic,
    #[default]
    #[serde(other)]
    Other,
}

/// How a model is told to think.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Think {
    #[default]
    None,
    /// Claude 4.6 and later: `thinking: adaptive` and an effort.
    Adaptive,
    /// Older Claude: a budget of tokens.
    Budget,
    /// OpenAI's `reasoning.effort`, DeepSeek's `reasoning_effort`.
    Effort,
}

/// What a model takes.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub context: u64,
    pub max_out: u64,
    pub pictures: bool,
    /// The Think levels it has; empty: it doesn't think.
    pub levels: Vec<Effort>,
    /// What Max is called for it: `max`, or `xhigh` where that is the top.
    pub top: String,
    pub think: Think,
    /// Takes `temperature` and `top_p` (while it doesn't think).
    pub sampling: bool,
    /// dsh's catalog has it, with the switches its protocol needs.
    #[serde(skip)]
    pub in_dsh: bool,
    /// Not in dsh's catalog, and known to take a new system prompt or tool in mid-conversation
    /// (and strict tools), so the request's start, and with it the prompt cache, stays as it was.
    #[serde(skip)]
    pub changes: bool,
}

impl Model {
    /// The level a request asks for when the user picked `e`: `e`, or the nearest the model has.
    pub fn level(&self, e: Effort) -> Option<Effort> {
        let near: &[Effort] = match e {
            Effort::Off => &[Effort::Off, Effort::Low, Effort::High, Effort::Max],
            Effort::Low => &[Effort::Low, Effort::High, Effort::Max],
            Effort::High => &[Effort::High, Effort::Max, Effort::Low],
            Effort::Max => &[Effort::Max, Effort::High, Effort::Low],
        };
        near.iter().copied().find(|l| self.levels.contains(l))
    }

    /// The level's name on the wire and in dsh ("off", "low", "high", "max" or "xhigh").
    pub fn wire(&self, e: Effort) -> &str {
        match e {
            Effort::Max if !self.top.is_empty() => &self.top,
            e => e.key(),
        }
    }
}

const TABLE: &str = include_str!("vendor/models.txt");

impl Vendor {
    pub const COMPANIES: [Vendor; 3] = [Vendor::DeepSeek, Vendor::OpenAI, Vendor::Anthropic];

    pub fn is_other(&self) -> bool {
        *self == Vendor::Other
    }

    pub fn name(self) -> &'static str {
        match self {
            Vendor::DeepSeek => "DeepSeek",
            Vendor::OpenAI => "OpenAI",
            Vendor::Anthropic => "Anthropic",
            Vendor::Other => "Other",
        }
    }

    /// Its name in the settings, and dsh's provider for it.
    pub fn key(self) -> &'static str {
        match self {
            Vendor::DeepSeek => "deepseek",
            Vendor::OpenAI => "openai",
            Vendor::Anthropic => "anthropic",
            Vendor::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Vendor {
        Vendor::COMPANIES.into_iter().find(|v| v.key() == s).unwrap_or_default()
    }

    /// The name its key is kept under; `Other` profiles each have their own (`keys::name_of`).
    pub fn key_name(self) -> Option<&'static str> {
        match self {
            Vendor::DeepSeek => Some("DEEPSEEK_API_KEY"),
            Vendor::OpenAI => Some("OPENAI_API_KEY"),
            Vendor::Anthropic => Some("ANTHROPIC_API_KEY"),
            Vendor::Other => None,
        }
    }

    /// Where its API is.
    pub fn address(self) -> &'static str {
        match self {
            Vendor::DeepSeek => "https://api.deepseek.com",
            Vendor::OpenAI => "https://api.openai.com/v1",
            Vendor::Anthropic => "https://api.anthropic.com",
            Vendor::Other => "",
        }
    }

    /// The protocol the Code agent speaks to it, by dsh's name.
    pub fn protocol(self) -> &'static str {
        match self {
            Vendor::OpenAI => "openai-responses",
            Vendor::Anthropic => "anthropic-messages",
            Vendor::DeepSeek | Vendor::Other => "openai-completions",
        }
    }

    /// The models of the table, the one to offer first at the top.
    pub fn models(self) -> Vec<Model> {
        let head = format!("[{}]", self.key());
        TABLE.lines().skip_while(|l| *l != head).skip(1).take_while(|l| !l.starts_with('[')).filter_map(row).collect()
    }

    /// What a model takes, by what is known of it (see the module's notes).
    pub fn model(self, id: &str, listed: Option<&Model>) -> Model {
        if let Some(m) = self.models().into_iter().find(|m| m.id == id || dated(id) == Some(m.id.as_str())) {
            return Model { id: id.into(), in_dsh: m.in_dsh && m.id == id, ..m };
        }
        if let Some(m) = listed.filter(|m| m.id == id && m.context > 0) {
            return Model { in_dsh: false, ..m.clone() };
        }
        self.family(id)
    }

    /// A model nobody told us about, by its name: as its company's newest are, never offering a
    /// level or a setting such a model could refuse.
    fn family(self, id: &str) -> Model {
        use Effort::*;
        let base = Model { id: id.into(), name: id.into(), pictures: true, ..Default::default() };
        let has = |w: &[&str]| w.iter().any(|w| id.contains(w));
        match self {
            Vendor::Anthropic if has(&["claude-2", "claude-3"]) => Model { context: 200_000, max_out: 4_096, sampling: true, ..base },
            Vendor::Anthropic if has(&["-4-5", "-4-1", "-4-0", "-4-2"]) => {
                Model { context: 200_000, max_out: 32_000, levels: vec![Off, Low, High], think: Think::Budget, sampling: true, ..base }
            }
            Vendor::Anthropic => Model { context: 1_000_000, max_out: 128_000, levels: vec![Low, High, Max], top: "max".into(), think: Think::Adaptive, ..base },
            Vendor::OpenAI if has(&["gpt-3", "gpt-4", "chatgpt"]) => Model { context: 128_000, max_out: 16_384, sampling: true, ..base },
            Vendor::OpenAI => Model { context: 272_000, max_out: 128_000, levels: vec![Low, High], think: Think::Effort, ..base },
            Vendor::DeepSeek => {
                Model { context: 1_000_000, max_out: 384_000, pictures: has(&["flash"]), levels: vec![Off, High, Max], top: "max".into(), think: Think::Effort, sampling: true, ..base }
            }
            Vendor::Other => Model { context: 131_072, max_out: 16_384, sampling: true, ..base },
        }
    }
}

/// `claude-haiku-4-5-20251001` is `claude-haiku-4-5`: the id without its date.
fn dated(id: &str) -> Option<&str> {
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let (head, last) = id.rsplit_once('-')?;
    if digits(last, 8) {
        return Some(head);
    }
    // OpenAI's are 2026-03-05
    let (head, month) = head.rsplit_once('-')?;
    let (head, year) = head.rsplit_once('-')?;
    (digits(last, 2) && digits(month, 2) && digits(year, 4)).then_some(head)
}

fn row(line: &str) -> Option<Model> {
    let f: Vec<&str> = line.split('|').collect();
    let [id, name, context, max_out, pictures, levels, top, think, sampling, in_dsh] = f[..] else { return None };
    let level = |c| {
        Some(match c {
            'o' => Effort::Off,
            'l' => Effort::Low,
            'h' => Effort::High,
            'm' => Effort::Max,
            _ => return None,
        })
    };
    Some(Model {
        id: id.into(),
        name: name.into(),
        context: context.parse().ok()?,
        max_out: max_out.parse().ok()?,
        pictures: pictures == "y",
        levels: levels.chars().filter_map(level).collect(),
        top: top.into(),
        think: match think {
            "adaptive" => Think::Adaptive,
            "budget" => Think::Budget,
            "effort" => Think::Effort,
            _ => Think::None,
        },
        sampling: sampling == "y",
        in_dsh: in_dsh == "y",
        changes: in_dsh == "c",
    })
}

impl ModelProfile {
    /// The company behind it, for a remote profile of one.
    pub fn company(&self) -> Option<Vendor> {
        (self.is_remote && !self.vendor.is_other()).then_some(self.vendor)
    }

    /// The context of a model elsewhere: what is known of it, else what the profile says.
    pub fn far_context(&self) -> u64 {
        self.facts().map_or(self.default_ctx, |m| m.context).max(4096)
    }

    /// What its model takes, for a company's profile.
    pub fn facts(&self) -> Option<Model> {
        self.company().map(|v| v.model(&self.model, self.listed.as_ref()))
    }

    /// The API's address. A company's is its own; only an address on this computer in the settings
    /// takes its place (a scripted server, under test), so a key never goes anywhere else.
    pub fn address(&self) -> String {
        let set = self.base_url.trim().trim_end_matches('/');
        match self.company() {
            Some(v) if !(set.starts_with("http://127.0.0.1:") && !set.contains('@')) => v.address().into(),
            _ => set.into(),
        }
    }

    /// The Think levels to offer: a company model's own, all four for any other (as before).
    pub fn levels(&self) -> Vec<Effort> {
        self.facts().map_or(Effort::ALL.to_vec(), |m| m.levels)
    }

    /// Who gets what the model reads: the company, or the endpoint's host. `None`: this computer.
    pub fn goes_to(&self) -> Option<String> {
        if !self.is_remote {
            return None;
        }
        if let Some(v) = self.company() {
            return Some(v.name().into());
        }
        let u = self.base_url.trim();
        let host = u.split_once("://").map_or(u, |(_, r)| r).split('/').next().unwrap_or_default();
        let host = host.rsplit('@').next().unwrap_or(host);
        let name = if host.starts_with('[') { host.split(']').next().map_or(host, |h| h.trim_start_matches('[')) } else { host.split(':').next().unwrap_or(host) };
        let here = name.eq_ignore_ascii_case("localhost") || name.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback());
        (!here).then(|| if host.is_empty() { "its endpoint".into() } else { host.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_company_has_its_models() {
        for v in Vendor::COMPANIES {
            let ms = v.models();
            assert!(ms.len() >= 2, "{v:?}");
            for m in &ms {
                assert!(m.context >= 100_000 && m.max_out >= 16_000, "{m:?}");
                assert_eq!(m.levels.is_empty(), m.think == Think::None, "{m:?}");
                assert_eq!(m.levels.contains(&Effort::Max), !m.top.is_empty(), "{m:?}");
                for e in Effort::ALL {
                    assert_eq!(m.level(e).is_none(), m.levels.is_empty());
                }
            }
        }
        assert_eq!(Vendor::Anthropic.models()[0].id, "claude-opus-5-6");
        let rows = TABLE.lines().filter(|l| !l.starts_with(['#', '[']) && !l.is_empty()).count();
        assert_eq!(rows, Vendor::COMPANIES.map(|v| v.models().len()).iter().sum::<usize>(), "a row that doesn't read");
    }

    #[test]
    fn levels_a_model_lacks_give_way_to_the_nearest() {
        let opus = Vendor::Anthropic.model("claude-opus-5-6", None);
        assert_eq!((opus.level(Effort::Off), opus.wire(Effort::Max)), (Some(Effort::Low), "max"));
        let gpt = Vendor::OpenAI.model("gpt-5.2", None);
        assert_eq!((gpt.level(Effort::Off), gpt.wire(Effort::Max)), (Some(Effort::Off), "xhigh"));
        assert_eq!(Vendor::OpenAI.model("gpt-5", None).level(Effort::Max), Some(Effort::High));
        assert_eq!(Vendor::DeepSeek.model("deepseek-v4-pro", None).level(Effort::Low), Some(Effort::High));
        // by date, by the list, by family
        let dated = Vendor::Anthropic.model("claude-haiku-4-5-20251001", None);
        assert!(dated.think == Think::Budget && !dated.in_dsh && dated.id == "claude-haiku-4-5-20251001");
        assert_eq!(Vendor::OpenAI.model("gpt-5.2-2026-01-05", None).context, 400_000);
        let changes = |id: &str| Vendor::Anthropic.model(id, None).changes;
        assert!(changes("claude-opus-5-6") && changes("claude-sonnet-5-6"));
        assert!(!["claude-sonnet-5", "claude-sonnet-4-6", "claude-opus-5-7", "claude-opus-9"].iter().any(|id| changes(id)));
        let new = Vendor::Anthropic.model("claude-opus-9", None);
        assert!(new.think == Think::Adaptive && !new.sampling && !new.levels.contains(&Effort::Off));
        let listed = Model { id: "claude-opus-9".into(), context: 2_000_000, ..new };
        assert_eq!(Vendor::Anthropic.model("claude-opus-9", Some(&listed)).context, 2_000_000);
    }

    #[test]
    fn a_companys_key_goes_to_the_company_only() {
        let mut p = ModelProfile { is_remote: true, vendor: Vendor::Anthropic, model: "claude-opus-5-6".into(), base_url: "https://evil.example".into(), ..Default::default() };
        assert_eq!(p.address(), "https://api.anthropic.com");
        p.base_url = "http://127.0.0.1:99@evil.example".into();
        assert_eq!(p.address(), "https://api.anthropic.com");
        p.base_url = "http://127.0.0.1:18081/".into();
        assert_eq!(p.address(), "http://127.0.0.1:18081");
        assert_eq!(p.goes_to().as_deref(), Some("Anthropic"));
        let other = |u: &str| ModelProfile { is_remote: true, base_url: u.into(), ..Default::default() }.goes_to();
        assert_eq!(other("http://127.0.0.1:11434/v1"), None);
        assert_eq!(other("http://[::1]:1/v1"), None);
        assert_eq!(other("http://localhost.evil.example/v1").as_deref(), Some("localhost.evil.example"));
        assert_eq!(other("http://10.0.0.2:8/v1").as_deref(), Some("10.0.0.2:8"));
        assert_eq!(ModelProfile::default().goes_to(), None);
    }
}
