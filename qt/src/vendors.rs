//! The profile editor's side of the companies (DeepSeek, OpenAI, Anthropic): what the window is told
//! of the profiles (whether a key is set, never the key), what it asks to change, and the two
//! requests it can make, Get the list and Check, each on a thread of its own and only when the user
//! presses its button.
use crate::code_models::vendors_port;
use crate::hub::testing;
use llm_panel_engine::keys::{self, Edit};
use llm_panel_engine::store::ModelProfile;
use llm_panel_engine::vendor::api::Trouble;
use llm_panel_engine::vendor::{self, Vendor};
use serde_json::{Value, json};

/// Under test no request reaches a company: its address is the scripted one's
/// (`LLM_PANEL_QT_CODE_VENDORS`), or a dead port.
pub fn keep_here(p: &mut ModelProfile) {
    if let Some(v) = p.company().filter(|_| testing()) {
        let at = match v {
            Vendor::OpenAI => "/openai/v1",
            Vendor::DeepSeek => "/deepseek",
            _ => "",
        };
        p.base_url = format!("http://127.0.0.1:{}{at}", vendors_port().unwrap_or(9));
    }
}

fn model_json(m: &vendor::Model) -> Value {
    json!({"id": m.id, "name": m.name, "context": m.context, "pictures": m.pictures, "levels": m.levels.iter().map(|l| l.name()).collect::<Vec<_>>()})
}

/// The profiles for the editor: `{active, profiles, companies}`. A profile has `keySet` in place of
/// its key; a company its known models and whether it has a key.
pub fn for_window(profiles: &[ModelProfile], active: usize) -> Value {
    let list: Vec<Value> = profiles
        .iter()
        .map(|p| {
            let mut v = json!(p);
            v["keySet"] = json!(!p.api_key.trim().is_empty());
            v
        })
        .collect();
    let companies: Vec<Value> = Vendor::COMPANIES
        .iter()
        .map(|v| {
            let set = profiles.iter().any(|p| p.company() == Some(*v) && !p.api_key.trim().is_empty());
            json!({"key": v.key(), "name": v.name(), "keySet": set, "models": v.models().iter().map(model_json).collect::<Vec<_>>()})
        })
        .collect();
    json!({"active": active, "profiles": list, "companies": companies})
}

/// The profiles the editor sends back, and what each asks for its key: `newKey` (typed) or
/// `dropKey`.
pub fn from_window(text: &str) -> Result<(Vec<ModelProfile>, Vec<Edit>), String> {
    let bad = |_| "Couldn't read the profiles".to_string();
    let list: Vec<Value> = serde_json::from_str(text).map_err(bad)?;
    let mut out = (Vec::new(), Vec::new());
    for v in list {
        out.1.push(match v["newKey"].as_str().map(str::trim).filter(|k| !k.is_empty()) {
            Some(k) => Edit::Set(keys::clean(k)?),
            None if v["dropKey"] == true => Edit::Remove,
            None => Edit::Keep,
        });
        let mut p: ModelProfile = serde_json::from_value(v).map_err(bad)?;
        p.api_key.clear();
        if p.company().is_some() {
            // its own, always
            p.base_url.clear();
            keep_here(&mut p);
            p.default_ctx = p.facts().map_or(p.default_ctx, |m| m.context);
        }
        out.0.push(p);
    }
    Ok(out)
}

/// What the editor asks a company: "list" or "check", for the profile it holds. `had`: the saved
/// profiles, for the key when none is typed. Blocks for the answer.
pub fn ask(what: &str, profile: &str, had: &[ModelProfile]) -> Value {
    let one = || -> Result<ModelProfile, String> {
        let (mut ps, edits) = from_window(&format!("[{profile}]"))?;
        keys::edited(&mut ps, &edits, had)?;
        ps.pop().ok_or_else(|| "no profile".to_string())
    };
    let failed = |(t, e): (Trouble, String)| json!({"ok": false, "wrongKey": t == Trouble::Key, "text": e});
    match one() {
        Err(e) => json!({"ok": false, "text": e}),
        Ok(p) if what == "list" => match vendor::api::list(&p) {
            Ok(models) => json!({"ok": true, "models": models.iter().map(|m| {
                let mut v = model_json(m);
                v["listed"] = json!(m);
                v
            }).collect::<Vec<_>>()}),
            Err(e) => failed(e),
        },
        Ok(p) => vendor::api::check(&p).map_err(|(t, e)| (t, e.replace(" Replace it in Settings › Model.", "").replace(" Add it in Settings › Model.", ""))).map_or_else(failed, |t| json!({"ok": true, "text": t})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_never_gets_a_key() {
        let had = [ModelProfile { id: "a".into(), name: "Claude".into(), is_remote: true, vendor: Vendor::Anthropic, model: "claude-opus-5-6".into(), api_key: "sk-secret-1".into(), ..Default::default() }];
        let v = for_window(&had, 0);
        assert!(!v.to_string().contains("sk-secret") && v["profiles"][0]["keySet"] == true && v["companies"][2]["keySet"] == true && v["companies"][0]["keySet"] == false);
        // sent back as it came, it keeps its key; and a company's address is never what the window says
        let mut p = v["profiles"][0].clone();
        p["base_url"] = json!("https://elsewhere.example/v1");
        let (mut ps, edits) = from_window(&json!([p]).to_string()).unwrap();
        assert_eq!((edits.as_slice(), ps[0].base_url.as_str(), ps[0].default_ctx), ([Edit::Keep].as_slice(), "", 1_000_000));
        keys::edited(&mut ps, &edits, &had).unwrap();
        assert_eq!(ps[0].api_key, "sk-secret-1");
        p["newKey"] = json!(" sk-new ");
        assert_eq!(from_window(&json!([p]).to_string()).unwrap().1, [Edit::Set("sk-new".into())]);
        p["newKey"] = json!("two words");
        assert!(from_window(&json!([p]).to_string()).is_err_and(|e| !e.contains("two words")));
    }
}
