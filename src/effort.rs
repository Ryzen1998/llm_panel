//! Thinking effort: how long the model thinks before it answers. Chat and the Code screen each keep their own
//! level, picked from a pill in the composer ("Think · High") and its small menu.
//!
//! The levels are the model's own. Qwen4's chat template knows off, low, high (its default) and xhigh. Basalt takes
//! them as the `reasoning_effort` values `none`, `low`, `high` and `max` (it reads `medium` as `high`), and jcode
//! passes these values to the server unchanged. So both screens send the same values, with no thinking budgets.
//!
//! The pill and its menu are the egui app's (`effort_ui.rs`).
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A thinking level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Value", into = "&'static str")]
pub enum Effort {
    /// No thinking: the model answers right away.
    Off,
    Low,
    /// The model's default, and Think's level before there were levels.
    #[default]
    High,
    Max,
}

impl From<Value> for Effort {
    /// An unknown value is the default, so a settings file from another version still loads.
    fn from(v: Value) -> Self {
        v.as_str().and_then(Effort::parse).unwrap_or_default()
    }
}

impl From<Effort> for &'static str {
    fn from(e: Effort) -> Self {
        e.key()
    }
}

impl Effort {
    pub const ALL: [Effort; 4] = [Effort::Off, Effort::Low, Effort::High, Effort::Max];

    /// What a request asks for: `level` while Think is on, else Off.
    pub fn effective(on: bool, level: Effort) -> Effort {
        if on { level } else { Effort::Off }
    }

    pub fn thinks(self) -> bool {
        self != Effort::Off
    }

    /// Picks this level for a Think switch and its level. Off turns Think off and keeps the level for next time.
    pub fn pick(self, on: &mut bool, level: &mut Effort) {
        *on = self.thinks();
        if self.thinks() {
            *level = self;
        }
    }

    /// Its name in `panel-state.json`.
    pub fn key(self) -> &'static str {
        match self {
            Effort::Off => "off",
            Effort::Low => "low",
            Effort::High => "high",
            Effort::Max => "max",
        }
    }

    /// The level a stored value names. Basalt's spellings count too: `medium` is `high` for Qwen4.
    pub fn parse(s: &str) -> Option<Effort> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Effort::Off,
            "low" => Effort::Low,
            "medium" | "high" => Effort::High,
            "max" | "xhigh" => Effort::Max,
            _ => return None,
        })
    }

    /// `reasoning_effort` as Basalt and jcode take it (`max` reaches Qwen4's template as `xhigh`).
    pub fn api(self) -> &'static str {
        match self {
            Effort::Off => "none",
            Effort::Low => "low",
            Effort::High => "high",
            Effort::Max => "max",
        }
    }

    /// The level for Glimmer: it knows low, medium, high and xhigh, and always thinks a little.
    pub fn glimmer(self) -> &'static str {
        match self {
            Effort::Off | Effort::Low => "low",
            Effort::High => "high",
            Effort::Max => "xhigh",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Effort::Off => "Off",
            Effort::Low => "Low",
            Effort::High => "High",
            Effort::Max => "Max",
        }
    }

    /// The menu's line under the name.
    pub fn line(self) -> &'static str {
        match self {
            Effort::Off => "No thinking. Answers right away.",
            Effort::Low => "Brief thinking. Quick answers.",
            Effort::High => "Thinks it through. The usual.",
            Effort::Max => "Longest thinking. Slowest answers.",
        }
    }

    /// Bars lit in the level meter.
    pub fn bars(self) -> usize {
        match self {
            Effort::Off => 0,
            Effort::Low => 1,
            Effort::High => 2,
            Effort::Max => 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_stored_by_name() {
        for e in Effort::ALL {
            let v = serde_json::to_value(e).unwrap();
            assert_eq!(v, Value::from(e.key()));
            assert_eq!(serde_json::from_value::<Effort>(v).unwrap(), e);
        }
    }

    #[test]
    fn unknown_values_load_as_the_default() {
        for v in [serde_json::json!("extreme"), serde_json::json!(3), Value::Null, serde_json::json!(true)] {
            assert_eq!(serde_json::from_value::<Effort>(v).unwrap(), Effort::High);
        }
        assert_eq!(Effort::parse(" MEDIUM "), Some(Effort::High));
        assert_eq!(Effort::parse("xhigh"), Some(Effort::Max));
        assert_eq!(Effort::parse("none"), Some(Effort::Off));
    }

    #[test]
    fn think_off_wins_over_the_level() {
        assert_eq!(Effort::effective(false, Effort::Max), Effort::Off);
        assert_eq!(Effort::effective(true, Effort::Low), Effort::Low);
        assert!(!Effort::Off.thinks() && Effort::Low.thinks());
    }

    #[test]
    fn off_keeps_the_level_for_next_time() {
        let (mut on, mut level) = (true, Effort::High);
        Effort::Max.pick(&mut on, &mut level);
        assert_eq!((on, level), (true, Effort::Max));
        Effort::Off.pick(&mut on, &mut level);
        assert_eq!((on, level), (false, Effort::Max));
        assert_eq!(Effort::effective(on, level), Effort::Off);
        Effort::Low.pick(&mut on, &mut level);
        assert_eq!(Effort::effective(on, level), Effort::Low);
    }

    #[test]
    fn the_server_gets_the_models_own_levels() {
        let api: Vec<&str> = Effort::ALL.iter().map(|e| e.api()).collect();
        assert_eq!(api, ["none", "low", "high", "max"]);
    }
}
