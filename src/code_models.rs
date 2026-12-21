//! The models of the Code screen: one for Plan and one for Build (every other mode), or one for
//! both, as before there was a choice. The app keeps [`CodeModels`] current; the engine gets the
//! choice (`Cmd::SetModels`) and never uses another model than the one picked.
//!
//! - A model elsewhere never waits for the one on this computer. While it plans, the local model
//!   that will build is loaded, if the user lets LocalLM start it by itself (`auto_start`).
//! - A plan approved before the model that builds is ready waits on its card, and the agent hears
//!   of it once the model is ready ([`CodeState::pump_models`]).
//! - The transcript says which model works from where, each time it changes ([`Item::Model`]).
use crate::agent::{ApprovalMode, Cmd, QuestionKind};
use crate::code_state::{CodeState, Item, Out};
use crate::effort::Effort;
use crate::server::Status;
use crate::store::{ModelProfile, Settings};
use std::time::{Duration, Instant};

/// A model the agent can use: a profile, as the screen needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeModel {
    /// The profile's id.
    pub id: String,
    pub name: String,
    /// Who gets what the model reads; `None`: it runs on this computer.
    pub goes_to: Option<String>,
    /// The Think levels it has.
    pub levels: Vec<Effort>,
    pub context: u64,
    /// LocalLM starts and stops its server.
    pub ours: bool,
    /// Why it can't be used now ("" when it can).
    pub off: String,
}

/// The local model's server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalServer {
    /// The profile it serves, or would.
    pub id: String,
    pub status: Status,
    pub n_ctx: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CodeModels {
    /// The profile in use in Chat first. Empty: the app has no choice of models here (egui).
    pub list: Vec<CodeModel>,
    /// The picks, by profile id; `None`: the profile in use.
    pub plan: Option<String>,
    pub build: Option<String>,
    pub local: Option<LocalServer>,
    pub auto_start: bool,
    /// The profiles the running agent was given; `None` while it doesn't run.
    pub given: Option<Vec<String>>,
    /// The picks the engine has heard of.
    pub told: Option<(Option<String>, Option<String>)>,
    /// A plan approved while the model that builds isn't ready, since when.
    pub building: Option<Instant>,
}

/// What stands between a model and its first request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Nothing: it's ready.
    Nothing,
    /// The local model isn't running.
    Start,
    Loading,
    /// It was removed, or can't be used: another has to be picked.
    Pick,
    /// The agent has to start again to have it.
    Restart,
}

impl Need {
    pub fn key(self) -> &'static str {
        match self {
            Need::Nothing => "",
            Need::Start => "start",
            Need::Loading => "loading",
            Need::Pick => "pick",
            Need::Restart => "restart",
        }
    }
}

/// The profiles of `s` the agent can be given, the one in use first: those with a model, an
/// address, and the key where a company wants one; of the local ones, the one [`local_of`] names.
pub fn usable(s: &Settings) -> Vec<&ModelProfile> {
    let local = local_of(s);
    let active = s.profile();
    std::iter::once(active)
        .chain(s.profiles.iter().filter(|p| p.id != active.id))
        .filter(|p| why_not(p, local).is_empty())
        .collect()
}

/// The local profile the Code screen can use: only one local model runs at a time, so it's the
/// one in use, or while that's elsewhere the one picked here, or the first there is.
pub fn local_of(s: &Settings) -> Option<&ModelProfile> {
    let active = s.profile();
    if !active.is_remote {
        return Some(active);
    }
    let local = |id: &Option<String>| s.profiles.iter().find(|p| !p.is_remote && Some(&p.id) == id.as_ref());
    local(&s.code_build_model).or_else(|| local(&s.code_plan_model)).or_else(|| s.profiles.iter().find(|p| !p.is_remote))
}

/// Whether a pick needs the local model while the profile in use is elsewhere.
pub fn wants_local(s: &Settings) -> bool {
    let is = |id: &Option<String>| id.as_ref().is_some_and(|id| s.profiles.iter().any(|p| p.id == *id && !p.is_remote));
    is(&s.code_plan_model) || is(&s.code_build_model)
}

fn why_not(p: &ModelProfile, local: Option<&ModelProfile>) -> String {
    if !p.is_remote {
        return if local.is_some_and(|l| l.id == p.id) { String::new() } else { "one local model at a time".into() };
    }
    if p.company().is_some() && p.model.trim().is_empty() {
        "no model set".into()
    } else if p.address().is_empty() {
        "no address set".into()
    } else if p.company().is_some() && p.api_key.trim().is_empty() {
        "no API key".into()
    } else {
        String::new()
    }
}

/// Every profile of `s`, the one in use first.
pub fn list(s: &Settings) -> Vec<CodeModel> {
    let local = local_of(s);
    let active = s.profile();
    std::iter::once(active)
        .chain(s.profiles.iter().filter(|p| p.id != active.id))
        .map(|p| CodeModel {
            id: p.id.clone(),
            name: p.name.clone(),
            goes_to: p.goes_to(),
            levels: p.levels(),
            context: if p.is_remote { p.far_context() } else { p.default_ctx },
            ours: !p.is_remote,
            off: why_not(p, local),
        })
        .collect()
}

impl CodeModels {
    /// Two models are picked, one per part.
    pub fn split(&self) -> bool {
        self.id_for(ApprovalMode::Plan) != self.id_for(ApprovalMode::Ask)
    }

    fn id_for(&self, mode: ApprovalMode) -> Option<&str> {
        let pick = if mode == ApprovalMode::Plan { &self.plan } else { &self.build };
        pick.as_deref().or_else(|| self.list.first().map(|m| m.id.as_str()))
    }

    /// The model `mode` works with; `None` when the one picked isn't there any more.
    pub fn of(&self, mode: ApprovalMode) -> Option<&CodeModel> {
        let id = self.id_for(mode)?;
        self.list.iter().find(|m| m.id == id)
    }

    pub fn need(&self, mode: ApprovalMode) -> Need {
        let Some(m) = self.of(mode).filter(|m| m.off.is_empty()) else { return Need::Pick };
        if self.given.as_ref().is_some_and(|g| !g.contains(&m.id)) {
            return Need::Restart;
        }
        if !m.ours {
            return Need::Nothing;
        }
        match self.local.as_ref().filter(|l| l.id == m.id).map(|l| l.status) {
            Some(Status::Ready) => Need::Nothing,
            Some(Status::Loading | Status::Stopping) => Need::Loading,
            _ => Need::Start,
        }
    }

    /// The level a request in `mode` asks for when the user picked `e` (Off when it has none).
    pub fn level(&self, mode: ApprovalMode, e: Effort) -> Effort {
        self.of(mode).and_then(|m| nearest(&m.levels, e)).unwrap_or(Effort::Off)
    }
}

fn nearest(levels: &[Effort], e: Effort) -> Option<Effort> {
    crate::vendor::Model { levels: levels.to_vec(), ..Default::default() }.level(e)
}

impl CodeState {
    /// Tells the engine the picks when they changed, starts the local model that builds while
    /// another plans, and sends an approval that waited for it.
    pub fn pump_models(&mut self) {
        if self.models.list.is_empty() || self.server.is_none() {
            return;
        }
        self.tell_models();
        let Some(since) = self.models.building else { return };
        let Some((i, QuestionKind::Plan)) = self.open_question() else {
            self.models.building = None;
            return;
        };
        match self.models.need(self.build_mode()) {
            Need::Nothing => {
                self.models.building = None;
                self.build(i);
            }
            // (the status can still be from before the start for a moment)
            Need::Start if since.elapsed() < Duration::from_secs(5) => {}
            Need::Loading => {}
            Need::Start => {
                self.models.building = None;
                self.out.push(Out::ToastErr("The model that builds didn't start. The plan is still here: see the server log, or pick another model for Build.".into()));
            }
            Need::Pick | Need::Restart => self.models.building = None,
        }
        self.wake_in(Duration::from_millis(500));
    }

    /// The picks, for an engine that hasn't heard of them.
    pub fn tell_models(&mut self) {
        let picks = (self.models.plan.clone(), self.models.build.clone());
        if !self.models.list.is_empty() && self.models.told.as_ref() != Some(&picks) {
            self.models.told = Some(picks.clone());
            self.send_cmd(Cmd::SetModels { plan: picks.0, build: picks.1 });
        }
    }

    /// The user's pick: a profile for `part` ("plan", "build" or "both"), or `None` for the one in
    /// use in Chat (for both). Picking one part pins the other to the model it has now, so that
    /// changing the model in Chat never moves it. Refused in the middle of a task when the model
    /// that would take over isn't ready.
    pub fn pick_model(&mut self, part: &str, id: Option<String>) {
        let mut m = self.models.clone();
        let now = |m: &CodeModels, mode| m.id_for(mode).map(str::to_string);
        match part {
            "plan" => (m.plan, m.build) = (id, now(&self.models, ApprovalMode::Ask)),
            "build" => (m.plan, m.build) = (now(&self.models, ApprovalMode::Plan), id),
            _ => (m.plan, m.build) = (id.clone(), id),
        }
        let moved = now(&m, self.mode()) != now(&self.models, self.mode());
        if self.running && moved && m.need(self.mode()) != Need::Nothing {
            return self.out.push(Out::ToastErr("That model isn't ready, and a task is running. Stop the task, or pick it when the task ends.".into()));
        }
        self.out.push(Out::Models(m.plan.clone(), m.build.clone()));
        self.models = m;
        self.tell_models();
        if self.running && moved {
            self.mark_model();
        }
    }

    /// "Build it": at once when the model that builds is ready; else that model starts, and the
    /// plan waits on its card. The same button takes the wait back.
    pub fn build_when_ready(&mut self, i: usize) {
        if self.models.building.take().is_some() {
            return;
        }
        if self.models.list.is_empty() {
            return self.build(i);
        }
        match self.models.need(self.build_mode()) {
            Need::Nothing => return self.build(i),
            Need::Pick => return self.out.push(Out::ToastErr("The model for Build can't be used now. Pick another one under the message box.".into())),
            Need::Restart => return self.out.push(Out::ToastErr("The agent has to start again to use this model. Stop the task, then send your message again.".into())),
            Need::Start => self.out.push(Out::StartModel),
            Need::Loading => {}
        }
        self.models.building = Some(Instant::now());
        self.wake_in(Duration::from_millis(500));
    }

    /// A task starts in Plan mode on a model elsewhere: the local one that builds gets ready.
    pub fn warm_up(&mut self) {
        let plans_elsewhere = self.mode() == ApprovalMode::Plan && self.models.of(ApprovalMode::Plan).is_some_and(|m| m.goes_to.is_some());
        if plans_elsewhere && self.models.auto_start && self.models.need(self.build_mode()) == Need::Start {
            self.out.push(Out::StartModel);
        }
    }

    /// Before a task's messages and at each change: a row naming the model that works from here,
    /// unless the last row says so, or there never was another.
    pub fn mark_model(&mut self) {
        let Some(m) = self.models.of(self.mode()) else { return };
        let last = self.items.iter().rev().find_map(|it| if let Item::Model { name, goes_to } = it { Some((name.as_str(), goes_to)) } else { None });
        let as_ever = last.is_none() && !self.models.split() && m.goes_to.is_none();
        if as_ever || last == Some((m.name.as_str(), &m.goes_to)) {
            return;
        }
        let row = Item::Model { name: m.name.clone(), goes_to: m.goes_to.clone() };
        self.items.push(row);
    }

    /// Why the mode can't change to `to` in the middle of a task: the model it works with isn't
    /// ready. (That model starts, if LocalLM may start it.)
    pub fn mode_waits(&mut self, to: ApprovalMode) -> Option<String> {
        if self.models.list.is_empty() || !self.running {
            return None;
        }
        let (now, then) = (self.models.of(self.mode())?.id.clone(), self.models.of(to).map(|m| (m.id.clone(), m.name.clone())));
        let need = self.models.need(to);
        match then {
            Some((id, _)) if id == now => None,
            _ if need == Need::Nothing => None,
            Some((_, name)) if matches!(need, Need::Start | Need::Loading) => {
                if need == Need::Start && self.models.auto_start {
                    self.out.push(Out::StartModel);
                    return Some(format!("{name} is loading. Change the mode once it's ready, or stop the task first."));
                }
                Some(if need == Need::Loading { format!("{name} is still loading. Change the mode once it's ready.") } else { format!("{name} isn't running. Start it, then change the mode.") })
            }
            _ => Some("The model for that mode can't be used now. Pick another one first.".into()),
        }
    }

    /// The model of the mode in use is up, or runs elsewhere. `None`: the app has no list.
    pub fn model_up_now(&self) -> Option<bool> {
        let need = self.models.need(self.mode());
        // (a profile edited meanwhile doesn't end the task: the agent still has it as it was)
        (!self.models.list.is_empty()).then_some(need == Need::Nothing || (need == Need::Restart && self.running))
    }

    /// Why the turn stopped, in plain words when a company's answer says it.
    pub fn why_stopped(&self, message: String) -> String {
        use crate::vendor::Vendor;
        let who = self.models.of(self.mode()).and_then(|m| m.goes_to.clone());
        let vendor = [Vendor::DeepSeek, Vendor::OpenAI, Vendor::Anthropic].into_iter().find(|v| Some(v.name()) == who.as_deref());
        match vendor.and_then(|v| crate::vendor::api::explain_dsh(v, &message)) {
            Some(said) => format!("{said}{} You can send again, or pick another model under the message box.", if said.ends_with(['.', '!', '?', ')']) { "" } else { "." }),
            None => message,
        }
    }

    /// The local model works for the task on its way, or will when its plan is approved: it isn't
    /// idle. Not while the agent waits for the user.
    pub fn uses_local(&self) -> bool {
        let ours = |m| self.models.of(m).is_some_and(|m| m.ours);
        let part = ours(self.mode()) || (self.mode() == ApprovalMode::Plan && ours(self.build_mode()));
        self.models.building.is_some() || (part && (self.running || self.compacting) && self.waiting().is_none() && self.open_question().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vendor::Vendor;

    fn settings() -> Settings {
        let p = |id: &str, v: Vendor, key: &str| ModelProfile { id: id.into(), name: id.into(), is_remote: true, vendor: v, model: v.models()[0].id.clone(), api_key: key.into(), ..Default::default() };
        Settings {
            profiles: vec![
                ModelProfile { id: "here".into(), name: "here".into(), ..Default::default() },
                p("claude", Vendor::Anthropic, "k"),
                p("gpt", Vendor::OpenAI, ""),
                ModelProfile { id: "other".into(), name: "other".into(), ..Default::default() },
            ],
            ..Default::default()
        }
    }

    fn models(s: &Settings, status: Status) -> CodeModels {
        CodeModels {
            list: list(s),
            plan: s.code_plan_model.clone(),
            build: s.code_build_model.clone(),
            local: local_of(s).map(|p| LocalServer { id: p.id.clone(), status, n_ctx: 0 }),
            ..Default::default()
        }
    }

    #[test]
    fn a_pick_is_never_replaced_by_another_model() {
        let mut s = settings();
        // no picks: the profile in use, for both
        let m = models(&s, Status::Stopped);
        assert!(!m.split() && m.of(ApprovalMode::Plan).unwrap().id == "here");
        assert_eq!((m.need(ApprovalMode::Plan), m.need(ApprovalMode::Ask)), (Need::Start, Need::Start));
        assert_eq!(usable(&s).iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["here", "claude"]);

        s.code_plan_model = Some("claude".into());
        s.code_build_model = Some("here".into());
        let m = models(&s, Status::Loading);
        assert!(m.split());
        // the plan doesn't wait for the local server; the build does
        assert_eq!((m.need(ApprovalMode::Plan), m.need(ApprovalMode::Turbo)), (Need::Nothing, Need::Loading));

        // Chat moves to Claude: Build stays on the local model
        s.active_profile = 1;
        let m = models(&s, Status::Ready);
        assert_eq!(m.of(ApprovalMode::Ask).unwrap().id, "here");
        assert!(wants_local(&s) && local_of(&s).unwrap().id == "here");
        assert_eq!(usable(&s)[0].id, "claude");

        // the key goes, then the profile: another has to be picked
        s.profiles[1].api_key.clear();
        assert_eq!(models(&s, Status::Ready).need(ApprovalMode::Plan), Need::Pick);
        s.active_profile = 0;
        s.profiles.remove(1);
        let m = models(&s, Status::Ready);
        assert!(m.of(ApprovalMode::Plan).is_none() && m.need(ApprovalMode::Plan) == Need::Pick);
        assert_eq!(m.need(ApprovalMode::Ask), Need::Nothing);
        // only one local model runs at a time
        s.code_build_model = Some("other".into());
        assert_eq!(models(&s, Status::Ready).need(ApprovalMode::Ask), Need::Pick);
    }

    #[test]
    fn levels_a_model_lacks_become_the_nearest() {
        let m = models(&settings(), Status::Ready);
        assert_eq!(m.level(ApprovalMode::Ask, Effort::Off), Effort::Off);
        let mut two = m.clone();
        two.plan = Some("claude".into());
        assert_eq!(two.level(ApprovalMode::Plan, Effort::Off), Effort::Low, "Opus 5.6 always thinks");
        assert_eq!(two.level(ApprovalMode::Plan, Effort::Max), Effort::Max);
    }
}
