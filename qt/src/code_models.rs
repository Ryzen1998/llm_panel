//! The Code screen's Plan and Build models between the chat thread (which has the profiles and the
//! local model's server) and the screen: what the state needs, whether the running dsh still has
//! the models as they are now, and the window's JSON. No key goes to the window.
use crate::hub;
use crate::session::Status as Shown;
use llm_panel_engine::agent::ApprovalMode;
use llm_panel_engine::code_models::{self as cm, CodeModel, LocalServer, Need};
use llm_panel_engine::code_state::CodeState;
use llm_panel_engine::dsh::models::{Route, routes};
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
    !hub::testing() || vendors_port().is_some()
}

/// The settings as dsh is given them: under test the local model is the scripted coder.
pub fn as_given(s: &Settings) -> Settings {
    let mut s = s.clone();
    if hub::testing() {
        let port = std::env::var("LLM_PANEL_QT_CODE_LLM").ok().and_then(|p| p.parse().ok()).unwrap_or(9);
        s.profiles.iter_mut().filter(|p| !p.is_remote).for_each(|p| p.port = port);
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
    Some(LocalServer { id: s.local_id.clone(), status, n_ctx: s.local_ctx })
}

/// The routes dsh would be given now. The local model's context counts only while its server says
/// it: a stopped one's isn't a reason to start dsh again.
fn wanted(s: &Settings, shown: Option<&Shown>, had: &[Route]) -> Vec<Route> {
    let s = as_given(s);
    let mut want = routes(&cm::usable(&s), 0);
    for r in want.iter_mut().filter(|r| r.facts.is_none()) {
        let was = had.iter().find(|h| h.profile == r.profile).map_or(0, |h| h.context);
        r.context = match local(shown).filter(|l| r.local && l.id == r.profile && l.status == Status::Ready && l.n_ctx > 0 && !hub::testing()) {
            Some(l) => l.n_ctx,
            None => was,
        };
    }
    want
}

/// Brings the state's models up to date.
pub fn sync(st: &mut CodeState, s: &Settings, shown: Option<&Shown>, view: &watch::View) {
    if !choice() || shown.is_none() {
        return;
    }
    let m = &mut st.models;
    m.list = cm::list(s);
    (m.plan, m.build) = (s.code_plan_model.clone(), s.code_build_model.clone());
    m.local = local(shown);
    m.auto_start = s.auto_start;
    // (a context that changed is no reason to refuse a message)
    let same = |a: &Route, b: &Route| Route { context: 0, ..a.clone() } == Route { context: 0, ..b.clone() };
    m.given = (view.dsh == watch::DshState::Ready)
        .then(|| wanted(s, shown, &view.routes).iter().filter(|w| view.routes.iter().any(|h| same(h, w))).map(|r| r.profile.clone()).collect());
}

/// The running dsh was given other models than these, and nothing keeps it from starting again.
pub fn stale(st: &CodeState, s: &Settings, shown: Option<&Shown>, view: &watch::View) -> bool {
    let idle = !st.running && !st.compacting && st.engine.is_some() && st.waiting().is_none() && st.open_question().is_none();
    if !choice() || shown.is_none() || !idle || view.dsh != watch::DshState::Ready {
        return false;
    }
    if view.exposed() {
        return true;
    }
    let mut want = wanted(s, shown, &view.routes);
    // (which one is dsh's default doesn't matter: each session is told its model)
    want.sort_by(|a, b| a.profile.cmp(&b.profile));
    let mut had = view.routes.clone();
    had.sort_by(|a, b| a.profile.cmp(&b.profile));
    want != had
}

fn model_json(m: &CodeModel) -> Value {
    json!({"id": m.id, "name": m.name, "goesTo": m.goes_to.clone().unwrap_or_default(), "ours": m.ours, "off": m.off, "levels": m.levels.iter().map(|l| l.key()).collect::<Vec<_>>()})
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
