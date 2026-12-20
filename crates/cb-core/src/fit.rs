//! Which of the installed models do the work on this PC, and whether there is one at all.
//!
//! The recommended pair needs a graphics card with some memory. Without one a large model writes about a word a second,
//! and two models at once fill the memory of an ordinary PC, so there one small model does everything. As long as there
//! is no model, notes wait for one, and go on by themselves when it comes.

use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cb_ollama::ModelInfo;
use cb_types::settings::{ModelFamily, ModelProfile, ModelSettings};
use cb_types::{CoreEvent, HostState, Settings, WaitReason};

use crate::api::Core;

const GB: u64 = 1_000_000_000;
/// A graphics card with less memory than this is no help (those built into a processor report a little, too).
const SUITABLE_GRAPHICS: u64 = 4 * GB;
/// The largest model that is still bearable on the processor alone.
const ON_PROCESSOR: u64 = 4 * GB;
/// Memory for Windows and the other programs.
const OTHERS: u64 = 3 * GB;
/// How often a model is looked for that may have been installed outside the app.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

/// What decides which models run well. The default says nothing, and then the models stay as they are set.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Machine {
    /// Bytes of memory.
    pub(crate) ram: Option<u64>,
    /// Bytes of memory on the best graphics card.
    pub(crate) graphics: Option<u64>,
    /// How many threads the processor runs at once.
    pub(crate) threads: Option<usize>,
}

impl Machine {
    pub(crate) fn this() -> Self {
        Self {
            ram: Some(cb_ollama_host::total_ram_bytes()).filter(|b| *b > 0),
            graphics: cb_ollama_host::graphics_memory_bytes(),
            threads: std::thread::available_parallelism().ok().map(std::num::NonZero::get),
        }
    }

    fn has_graphics(self) -> bool {
        self.graphics.is_none_or(|bytes| bytes >= SUITABLE_GRAPHICS)
    }

    /// Whether there is memory for this model at all.
    fn holds(self, model: &ModelInfo) -> bool {
        self.ram.is_none_or(|ram| model.size + OTHERS <= ram)
    }

    /// Whether this model runs at a fair speed.
    fn suits(self, model: &ModelInfo) -> bool {
        self.holds(model)
            && match self.graphics {
                None => true,
                // What doesn't fit on the card runs on the processor, so a little more is fine.
                Some(bytes) if self.has_graphics() => model.size <= bytes + bytes / 2,
                Some(_) => model.size <= ON_PROCESSOR,
            }
    }

    /// The model to install where there is none.
    fn recommended(self) -> &'static str {
        if self.ram.is_some_and(|ram| ram < 3 * GB + OTHERS) { "qwen3.5:2b" } else { "qwen3.5:4b" }
    }
}

/// Ollama also lists models that run on its servers. What people write stays here, so those are never used.
fn runs_elsewhere(name: &str) -> bool {
    name.rsplit(':').next().is_some_and(|tag| tag == "cloud" || tag.ends_with("-cloud"))
}

fn same(a: &str, b: &str) -> bool {
    a.strip_suffix(":latest").unwrap_or(a) == b.strip_suffix(":latest").unwrap_or(b)
}

/// The models to work with: the ones in the settings where they are installed and this PC can run them, else the best
/// of the others. `None`: nothing installed will do.
fn choose(set: &ModelSettings, installed: &[ModelInfo], pc: Machine) -> Option<ModelSettings> {
    let is_set = |m: &ModelInfo| same(&m.name, &set.primary.name) || same(&m.name, &set.fast.name);
    // The app asks its models to think, which not every model can.
    let usable = installed
        .iter()
        .filter(|m| !runs_elsewhere(&m.name) && pc.holds(m))
        .filter(|m| is_set(m) || m.capabilities.iter().any(|c| c == "thinking"));
    let usable: Vec<&ModelInfo> = usable.collect();
    let as_set = |p: &ModelProfile| usable.iter().any(|m| same(&m.name, &p.name) && pc.suits(m)).then(|| p.clone());
    let profile = |m: &&ModelInfo| {
        if same(&m.name, &set.primary.name) {
            return set.primary.clone();
        }
        ModelProfile {
            name: m.name.clone(),
            num_ctx: m.context_length.map_or(set.fast.num_ctx, |most| most.min(set.fast.num_ctx)),
            family: if same(&m.name, &set.fast.name) { set.fast.family } else { family(&m.name) },
            ..set.fast.clone()
        }
    };
    let is_qwen = |m: &ModelInfo| m.name.starts_with("qwen");
    let mut primary = as_set(&set.primary)
        .or_else(|| as_set(&set.fast))
        .or_else(|| usable.iter().filter(|m| pc.suits(m)).max_by_key(|m| (is_qwen(m), m.size)).map(profile))
        // Slow, but someone installed it.
        .or_else(|| usable.iter().min_by_key(|m| m.size).map(profile))?;
    let mut fast = as_set(&set.fast).filter(|_| pc.has_graphics()).unwrap_or_else(|| primary.clone());
    if !pc.has_graphics() {
        primary.num_ctx = primary.num_ctx.min(set.fast.num_ctx);
        fast.num_ctx = primary.num_ctx;
    }
    if pc.threads.is_some_and(|n| n <= 8) {
        // Ollama knows how many there are to use.
        primary.num_thread = None;
        fast.num_thread = None;
    }
    Some(ModelSettings { primary, fast, ..set.clone() })
}

fn family(name: &str) -> ModelFamily {
    match name {
        n if n.starts_with("qwen3.5") => ModelFamily::Qwen35,
        n if n.starts_with("qwen3.6") => ModelFamily::Qwen36,
        n if n.starts_with("qwen4") => ModelFamily::Qwen4,
        _ => ModelFamily::Other,
    }
}

#[derive(Default)]
struct State {
    machine: Machine,
    /// `None` until Ollama has answered.
    installed: Option<Vec<ModelInfo>>,
    /// There is an AI to do the work.
    ready: bool,
    /// What the PC is busy with (`quiet`).
    busy: Option<WaitReason>,
}

/// What is known of the models on this PC.
#[derive(Default)]
pub(crate) struct Fit(Mutex<State>);

impl Fit {
    pub(crate) fn new(machine: Machine) -> Self {
        Self(Mutex::new(State { machine, ..State::default() }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The settings with the models that do the work here.
    pub(crate) fn fitted(&self, s: &Settings) -> Settings {
        let state = self.state();
        let models = state.installed.as_ref().and_then(|list| choose(&s.models, list, state.machine));
        models.map_or_else(|| s.clone(), |models| Settings { models, ..s.clone() })
    }

    /// The model to install, when none of the installed ones will do.
    pub(crate) fn missing(&self, s: &Settings) -> Option<String> {
        let state = self.state();
        let none = state.installed.as_ref().is_some_and(|list| choose(&s.models, list, state.machine).is_none());
        none.then(|| state.machine.recommended().to_owned())
    }

    /// Why notes have to wait, if they do.
    fn why(&self) -> Option<WaitReason> {
        let state = self.state();
        if state.ready { state.busy.clone() } else { Some(WaitReason::ModelUnavailable) }
    }
}

/// Holds notes back while there is no AI, or while the PC is busy.
pub(crate) fn hold_notes(c: &Core) {
    c.enricher.hold(c.fit.why());
}

/// As [`hold_notes`], with what the PC is busy with now.
pub(crate) fn hold_while(c: &Core, busy: Option<WaitReason>) {
    c.fit.state().busy = busy;
    hold_notes(c);
}

/// Asks Ollama what is installed and sets the work up for that.
pub(crate) async fn look(c: &Core) {
    let installed = match c.host.state() {
        HostState::External { .. } | HostState::Owned { .. } => match c.client.tags().await {
            Ok(list) => Some(list),
            Err(e) => {
                tracing::warn!(%e, "could not ask Ollama for its models");
                return c.sched.models_chosen();
            }
        },
        HostState::NotInstalled | HostState::Unreachable { .. } => None,
        // It will be one of the others in a moment.
        HostState::Probing | HostState::Starting { .. } | HostState::Stopping => return,
    };
    let s = c.settings();
    let before = (c.fit.fitted(&s).models, c.fit.missing(&s));
    c.fit.state().installed.clone_from(&installed);
    let missing = c.fit.missing(&s);
    let fitted = c.fit.fitted(&s);
    c.fit.state().ready = installed.is_some() && missing.is_none();
    if before.0 != fitted.models {
        tracing::info!(primary = %fitted.models.primary.name, fast = %fitted.models.fast.name, "models chosen");
        let (profiles, policy) = crate::start::profiles_for(&fitted, &c.host);
        c.sched.update_profiles(profiles, policy).await;
    }
    if installed.is_some() {
        c.sched.models_chosen();
    }
    hold_notes(c);
    if before.1 != missing {
        c.emit(CoreEvent::System(crate::api::system_status(c)));
    }
}

/// Keeps up with Ollama coming and going, and with models installed while the app is open.
pub(crate) async fn keep_up(c: Weak<Core>) {
    let Some(mut host) = c.upgrade().map(|c| c.host.watch()) else { return };
    loop {
        let waits = {
            let Some(c) = c.upgrade().filter(|c| !c.stopped.load(Ordering::Acquire)) else { return };
            look(&c).await;
            matches!(c.host.state(), HostState::External { .. } | HostState::Owned { .. }) && !c.fit.state().ready
        };
        tokio::select! {
            changed = host.changed() => if changed.is_err() { return },
            () = tokio::time::sleep(LOOK_AGAIN), if waits => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str, size: f64) -> ModelInfo {
        ModelInfo {
            name: name.into(),
            digest: String::new(),
            size: (size * GB as f64) as u64,
            family: String::new(),
            parameter_size: String::new(),
            quantization: String::new(),
            context_length: None,
            capabilities: vec!["completion".into(), "thinking".into()],
        }
    }

    fn pc(ram: u64, graphics: u64) -> Machine {
        Machine { ram: Some(ram * GB), graphics: Some(graphics * GB), threads: Some(16) }
    }

    fn names(installed: &[ModelInfo], pc: Machine) -> Option<(String, String)> {
        choose(&ModelSettings::default(), installed, pc).map(|m| (m.primary.name, m.fast.name))
    }

    fn pair(a: &str, b: &str) -> Option<(String, String)> {
        Some((a.into(), b.into()))
    }

    #[test]
    fn each_pc_gets_what_it_can_run() {
        let both = [model("qwen3.5:9b", 6.6), model("qwen3.5:4b", 3.3)];
        // As set: a card with 8 GB, and a PC that says nothing about itself.
        assert_eq!(choose(&ModelSettings::default(), &both, pc(32, 8)), Some(ModelSettings::default()));
        assert_eq!(choose(&ModelSettings::default(), &both, Machine::default()), Some(ModelSettings::default()));
        // No card worth using, or a small one: the small model, and only that.
        assert_eq!(names(&both, pc(16, 0)), pair("qwen3.5:4b", "qwen3.5:4b"));
        assert_eq!(names(&both, pc(16, 4)), pair("qwen3.5:4b", "qwen3.5:4b"));
        // Only the large one is there: better slow than not at all, as long as there is memory for it.
        assert_eq!(names(&both[..1], pc(16, 0)), pair("qwen3.5:9b", "qwen3.5:9b"));
        assert_eq!(names(&both[..1], pc(8, 0)), None);
        // Others will do, too.
        let others = [model("qwen3:8b", 5.2), model("deepseek-r1:8b", 5.5), model("qwen3:1.7b", 1.4)];
        assert_eq!(names(&others, pc(32, 8)), pair("qwen3:8b", "qwen3:8b"));
        assert_eq!(names(&others, pc(8, 0)), pair("qwen3:1.7b", "qwen3:1.7b"));
        assert_eq!(names(&[], pc(32, 8)), None);
    }

    /// What people write stays on this PC.
    #[test]
    fn a_model_on_a_server_is_never_used() {
        let mut set = ModelSettings::default();
        set.primary.name = "qwen3.5:397b-cloud".into();
        let list = [model("qwen3.5:397b-cloud", 0.0), model("glm-5:cloud", 0.0)];
        assert_eq!(choose(&set, &list, Machine::default()), None);
        let chosen = choose(&set, &[model("qwen3.5:397b-cloud", 0.0), model("qwen3.5:4b", 3.3)], pc(32, 8)).unwrap();
        assert_eq!(chosen.primary.name, "qwen3.5:4b");
    }
}
