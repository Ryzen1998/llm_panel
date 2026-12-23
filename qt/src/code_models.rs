//! The Code screen's Plan and Build models between the chat thread (which has the profiles and the
//! local model's server) and the screen: what the state needs, whether the running dsh still has
//! the models as they are now, and the window's JSON. No key goes to the window.
use crate::hub;
use crate::session::Status as Shown;
use llm_panel_engine::agent::ApprovalMode;
use llm_panel_engine::code_models::{CodeModel, LocalServer, Need};
use llm_panel_engine::code_state::CodeState;
use llm_panel_engine::dsh::watch;
use llm_panel_engine::effort::Effort;
use llm_panel_engine::server::Status;
use llm_panel_engine::store::Settings;
use serde_json::{Value, json};

/// Under test: the port of the scripted companies (`tests/dsh/fake_vendors.py`).
pub fn vendors_port() -> Option<u16> {
    std::env::var("LLM_PANEL_QT_CODE_VENDORS").ok().and_then(|p| p.parse().ok()).filter(|p| *p != 8080)
}

/// Whether the screen has a choice of models: not in a test with only the scripted coder.
pub fn choice() -> bool {
    !hub::scripted() || vendors_port().is_some() || glimmer_port().is_some()
}

/// Under test: the port of a Glimmer that runs already (`hub::settings`): the Code screen uses it as it is.
pub fn glimmer_port() -> Option<u16> {
    std::env::var("LLM_PANEL_QT_GLIMMER").ok().and_then(|p| p.parse().ok()).filter(|p| *p != 8080)
}

/// The settings as dsh is given them: under test the local model is the scripted coder.
pub fn as_given(s: &Settings) -> Settings {
    let mut s = s.clone();
    if hub::scripted() {
        let port = std::env::var("LLM_PANEL_QT_CODE_LLM").ok().and_then(|p| p.parse().ok()).unwrap_or(9);
        s.profiles.iter_mut().filter(|p| !p.is_remote && !(p.is_glimmer() && glimmer_port().is_some())).for_each(|p| p.port = port);
    }
    s
}

fn local(shown: Option<&Shown>) -> Option<LocalServer> {
    let s = shown.filter(|s| !s.local_id.is_empty())?;
    let status = match s.local_state.as_str() {
        "ready" => Status::Ready,
        "loading" => Status::Loading,
        "stopping" => Status::Stopping,
        "failed" => Status::Crashed,
        _ => Status::Stopped,
    };
    Some(LocalServer { id: s.local_id.clone(), status, n_ctx: if hub::scripted() && glimmer_port().is_none() { 0 } else { s.local_ctx } })
}

/// Brings the state's models up to date (`CodeState::follow_models`).
pub fn sync(st: &mut CodeState, s: &Settings, shown: Option<&Shown>, view: &watch::View) {
    if choice() && shown.is_some() {
        st.follow_models(&as_given(s), local(shown), view);
    }
}

/// The running dsh was given other models than these, and nothing keeps it from starting again.
pub fn stale(st: &CodeState, s: &Settings, shown: Option<&Shown>, view: &watch::View) -> bool {
    if !choice() || shown.is_none() || !st.may_restart(view) {
        return false;
    }
    // (dsh was started without the wall, and a key has been saved since)
    if view.exposed() {
        return true;
    }
    st.models_stale(&as_given(s), view)
}

fn model_json(m: &CodeModel) -> Value {
    json!({"id": m.id, "name": m.name, "goesTo": m.goes_to.clone().unwrap_or_default(), "ours": m.ours, "glimmer": m.glimmer, "off": m.off, "levels": m.levels.iter().map(|l| l.key()).collect::<Vec<_>>()})
}

/// For the window: the choice, the model that works now and what it still needs.
pub fn json(st: &CodeState, think: Effort) -> Value {
    let m = &st.models;
    if m.list.is_empty() {
        return Value::Null;
    }
    let mode = st.mode();
    json!({
        "list": m.list.iter().map(model_json).collect::<Vec<_>>(),
        "plan": m.of(ApprovalMode::Plan).map(model_json),
        "build": m.of(ApprovalMode::Ask).map(model_json),
        "picked": m.plan.is_some() || m.build.is_some(),
        "split": m.split(),
        "now": m.of(mode).map(model_json),
        "need": m.need(mode).key(),
        "think": m.level(mode, think).key(),
    })
}

/// The plan card's: the model that builds, and what it still needs.
pub fn build_json(st: &CodeState) -> Value {
    let m = &st.models;
    let mode = st.build_mode();
    match m.of(mode) {
        _ if m.list.is_empty() => Value::Null,
        None => json!({"name": "", "need": Need::Pick.key(), "waits": false}),
        Some(b) => json!({"name": b.name, "goesTo": b.goes_to, "need": m.need(mode).key(), "waits": m.building.is_some(), "other": m.split()}),
    }
}
