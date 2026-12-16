//! FakeOllama's server state: installed models, the resident set behind `/api/ps` (with Ollama's reload rule, the
//! scheduler's in-flight counts, capacity and VRAM eviction that never cuts a busy model), foreign-model bookkeeping,
//! reply cursors, the per-model prefix cache and the activity used for "busy" decode speeds. Pure data plus methods;
//! the HTTP side (including the load queue and the waits) lives in `serve`.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use super::{
    EvictionKind, FakeFootprint, FakeLoaded, FakeModel, OllamaScript, RecordedRequest,
    ScriptedReply,
};
pub(super) use crate::wire::LoadOpts;
use crate::wire::{self, KeepAlive};

/// `OLLAMA_KEEP_ALIVE`'s default: 5 minutes.
const DEFAULT_KEEP_ALIVE: Duration = Duration::from_secs(300);
/// Default KV-cache growth of a model's resident size per context token.
const KV_BYTES_PER_CTX_TOKEN: u64 = 32 * 1024;
/// Default `load_duration` of a request that loads (or reloads) a model.
const DEFAULT_LOAD_MS: u64 = 1500;
/// `load_duration` of a request served by an already-resident model (observed: 5.7 ms).
pub(super) const RESIDENT_LOAD_NS: u64 = 5_708_100;

/// When a resident model leaves `/api/ps`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Expiry {
    /// keep_alive < 0.
    Never,
    /// Purged lazily once tokio's clock passes it.
    At(Instant),
    /// `FakeLoaded::expires_at: Some(..)`: shown verbatim, never purged.
    Shown(String),
    /// `FakeLoaded::expires_at: None`: shown as now + 5 minutes until a request names the model; never purged.
    Default,
}

/// One resident model.
#[derive(Clone, Debug)]
pub(super) struct Resident {
    pub name: String,
    pub size: u64,
    pub size_vram: u64,
    /// `size_vram` while another model is resident too (`FakeFootprint::size_vram_shared`).
    pub shared_vram: Option<u64>,
    pub context_length: u32,
    /// `None` for models put in place by the test (`set_loaded`): their load options are unknown.
    pub opts: Option<LoadOpts>,
    pub foreign: bool,
    pub expiry: Expiry,
    pub last_used: u64,
    /// Identifies this resident copy (a reload gets a new id).
    pub load_id: u64,
    /// The prefix cache: everything the runner evaluated last (prompt + reply).
    pub cache: String,
    /// The tokens in `cache` (prompt_eval_count + eval_count of the request that filled it).
    pub cache_tokens: u32,
    /// Generation requests in flight on this copy (Ollama's `refCount`). A busy copy is never purged or evicted: a
    /// load that needs its room waits until it is idle.
    pub busy: u32,
    /// The keep_alive of the last request that used this copy (`None`: the 5 minute default); the expiry timer
    /// restarts from it when the copy goes idle, like Ollama's `sessionDuration`.
    pub keep_alive: Option<KeepAlive>,
    /// Chosen to make room, or unloaded, while busy: it leaves as soon as its last request ends.
    pub expiring: bool,
    /// The foreign eviction to record when an `expiring` copy actually leaves (request index, how).
    pub pending_eviction: Option<(usize, EvictionKind)>,
}

/// What a request needs from the resident set.
#[derive(Clone, Copy, Debug)]
pub(super) struct Need<'a> {
    pub name: &'a str,
    pub opts: LoadOpts,
    pub keep_alive: Option<KeepAlive>,
}

/// `use_model` cannot load yet: a busy model has to finish first (it has been marked to leave once idle). The caller
/// waits for an idle notification and tries again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MustWait;

/// The outcome of one eviction step.
enum Room {
    /// An idle model left.
    Evicted,
    /// Only busy candidates are left; the least recently used one leaves once idle.
    Wait,
    /// No candidate at all.
    Nothing,
}

/// What `use_model` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Use {
    pub load_id: u64,
    /// The request loaded or reloaded the model.
    pub loaded: bool,
    pub load_ns: u64,
    pub context_length: u32,
}

/// Decode and prefill speeds for one request's metrics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Speeds {
    pub decode: f64,
    pub decode_busy: f64,
    pub prefill: f64,
}

/// Generation activity of one model, for `FakeFootprint::decode_tok_s_busy`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Activity {
    pub active: u32,
    pub last: Instant,
}

/// Server capacity: `max_loaded` (0 = Ollama's automatic 3) and `vram_bytes`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    pub max_loaded: usize,
    pub vram_bytes: u64,
}

impl Limits {
    pub(super) fn of(script: &OllamaScript) -> Self {
        let max_loaded = if script.max_loaded == 0 {
            3
        } else {
            script.max_loaded
        };
        Self {
            max_loaded: usize::try_from(max_loaded).unwrap_or(usize::MAX),
            vram_bytes: script.vram_bytes,
        }
    }
}

pub(super) struct State {
    pub requests: Vec<RecordedRequest>,
    pub evictions: Vec<(usize, String, EvictionKind)>,
    pub installed: Vec<FakeModel>,
    pub registry: Vec<FakeModel>,
    pub resident: Vec<Resident>,
    pub footprints: Vec<FakeFootprint>,
    pub discovery_until: Instant,
    /// Pull progress per layer digest (a later pull resumes from here).
    pub pulled: HashMap<String, u64>,
    pub activity: HashMap<String, Activity>,
    cursors: Vec<usize>,
    seq: u64,
}

impl State {
    pub(super) fn new(script: &OllamaScript, now: Instant) -> Self {
        Self {
            requests: Vec::new(),
            evictions: Vec::new(),
            installed: script.models.clone(),
            registry: default_registry(),
            resident: Vec::new(),
            footprints: Vec::new(),
            discovery_until: now + script.gpu_discovery_delay,
            pulled: HashMap::new(),
            activity: HashMap::new(),
            cursors: vec![0; script.replies.len()],
            seq: 0,
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Records a request; returns its index in `requests()`.
    pub(super) fn record(&mut self, path: &str, body: Value, at: Instant) -> usize {
        self.requests.push(RecordedRequest {
            path: path.to_owned(),
            body,
            at,
        });
        self.requests.len() - 1
    }

    /// Drops idle models whose keep_alive ran out (Ollama's expiry timer, evaluated lazily on tokio's clock; the
    /// timer only runs while a model is idle).
    pub(super) fn purge(&mut self, now: Instant) {
        self.resident
            .retain(|r| r.busy > 0 || !matches!(r.expiry, Expiry::At(t) if t <= now));
    }

    pub(super) fn installed_model(&self, name: &str) -> Option<&FakeModel> {
        self.installed.iter().find(|m| m.name == name)
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.resident.iter().position(|r| r.name == name)
    }

    /// The model as `/api/show` and `/api/tags` see it: installed, or resident only (another client's model).
    pub(super) fn model_info(&self, name: &str) -> Option<FakeModel> {
        if let Some(m) = self.installed_model(name) {
            return Some(m.clone());
        }
        self.resident
            .iter()
            .find(|r| r.name == name)
            .map(|r| FakeModel {
                name: r.name.clone(),
                size: r.size,
                capabilities: Vec::new(),
                thinking_values: Vec::new(),
            })
    }

    pub(super) fn footprint(&self, name: &str, num_ctx: u32) -> Option<&FakeFootprint> {
        self.footprints
            .iter()
            .find(|f| f.model == name && f.num_ctx == num_ctx)
            .or_else(|| {
                self.footprints
                    .iter()
                    .find(|f| f.model == name && f.num_ctx == 0)
            })
    }

    pub(super) fn speeds(&self, name: &str, num_ctx: u32, tokens_per_s: f32) -> Speeds {
        let positive = |v: &f32| v.is_finite() && *v > 0.0;
        let base = Some(tokens_per_s)
            .filter(positive)
            .map_or(1000.0, f64::from);
        let fp = self.footprint(name, num_ctx);
        let decode = fp
            .and_then(|f| f.decode_tok_s)
            .filter(positive)
            .map_or(base, f64::from);
        let decode_busy = fp
            .and_then(|f| f.decode_tok_s_busy)
            .filter(positive)
            .map_or(decode, f64::from);
        let prefill = fp
            .and_then(|f| f.prefill_tok_s)
            .filter(positive)
            .map_or(decode * 50.0, f64::from);
        Speeds {
            decode,
            decode_busy,
            prefill,
        }
    }

    /// Records that request `req` disturbed the foreign model `name`, once per request and model (a request that
    /// waits for a busy model is evaluated again).
    fn record_foreign(&mut self, req: usize, name: &str, how: EvictionKind) {
        if !self
            .evictions
            .iter()
            .any(|(i, n, _)| *i == req && n == name)
        {
            self.evictions.push((req, name.to_owned(), how));
        }
    }

    /// A `keep_alive: 0` request with nothing to generate (Ollama's `expireRunner`): unloads `name` if resident, at
    /// once when idle, else as soon as its in-flight requests end (it stays in `/api/ps` until then). A foreign model
    /// is recorded as [`EvictionKind::KeepAliveZero`] right away.
    pub(super) fn unload(&mut self, req: usize, name: &str) {
        let Some(i) = self.position(name) else {
            return;
        };
        if self.resident[i].foreign {
            self.record_foreign(req, name, EvictionKind::KeepAliveZero);
        }
        let r = &mut self.resident[i];
        if r.busy > 0 {
            r.expiring = true;
        } else {
            self.resident.remove(i);
        }
    }

    /// Whether the resident copy `r` can serve `opts` without a reload (Ollama's needsReload).
    fn compatible(r: &Resident, opts: LoadOpts) -> bool {
        match r.opts {
            Some(o) => o == opts,
            // Unknown options: all /api/ps shows is the context and whether the model sits on the GPU.
            None => r.context_length == opts.num_ctx && (r.size_vram > 0) == opts.on_gpu(),
        }
    }

    /// How a request naming the foreign model it names disturbs it.
    fn naming_kind(keep_alive: Option<KeepAlive>) -> EvictionKind {
        if keep_alive.is_some_and(KeepAlive::is_unload) {
            EvictionKind::KeepAliveZero
        } else {
            EvictionKind::Reload
        }
    }

    /// The scheduler's fast path: serves the request from a resident copy of `need.name` whose load options match
    /// (Ollama's `getRunner` uses a loaded runner directly, bypassing the load queue, even one marked to expire).
    /// `None` (nothing changed) when the model is not resident or would reload.
    pub(super) fn use_resident(&mut self, req: usize, need: Need<'_>, now: Instant) -> Option<Use> {
        let i = self.position(need.name)?;
        if !Self::compatible(&self.resident[i], need.opts) {
            return None;
        }
        if self.resident[i].foreign {
            self.record_foreign(req, need.name, Self::naming_kind(need.keep_alive));
        }
        let seq = self.next_seq();
        let r = &mut self.resident[i];
        r.last_used = seq;
        r.keep_alive = need.keep_alive;
        r.expiry = expiry_for(need.keep_alive, now);
        Some(Use {
            load_id: r.load_id,
            loaded: false,
            load_ns: RESIDENT_LOAD_NS,
            context_length: r.context_length,
        })
    }

    /// A request that needs `need.name` resident with `need.opts`: serves it from the resident copy when the options
    /// match, otherwise (re)loads it like Ollama's scheduler. A model in the way leaves at once when idle; when only
    /// busy models could make room, the least recently used of them is marked to leave once idle and the request
    /// must wait ([`MustWait`]): the scheduler never cuts a model that is serving a request. Order: the same model's
    /// incompatible copy, then `max_loaded`, then VRAM (idle models first, least recently used first; a GPU load
    /// that still does not fit once no GPU model is left loads partially offloaded).
    ///
    /// Every request naming a foreign model is recorded in `evictions` (once), and so is every eviction of one (when
    /// it actually leaves).
    pub(super) fn use_model(
        &mut self,
        req: usize,
        need: Need<'_>,
        limits: Limits,
        now: Instant,
    ) -> Result<Use, MustWait> {
        if let Some(used) = self.use_resident(req, need, now) {
            return Ok(used);
        }
        let name = need.name;
        let opts = need.opts;
        if let Some(i) = self.position(name) {
            // Resident with other load options: Ollama reloads it, after its in-flight requests end.
            if self.resident[i].foreign {
                self.record_foreign(req, name, Self::naming_kind(need.keep_alive));
            }
            let r = &mut self.resident[i];
            if r.busy > 0 {
                r.expiring = true;
                return Err(MustWait);
            }
            self.resident.remove(i);
        }

        loop {
            if self.resident.len() < limits.max_loaded {
                break;
            }
            match self.make_room(req, |_| true) {
                Room::Evicted => {}
                Room::Wait => return Err(MustWait),
                Room::Nothing => break,
            }
        }
        let fp = self.footprint(name, opts.num_ctx).cloned();
        let base = self.installed_model(name).map_or(0, |m| m.size);
        let (size, gpu_vram) = match &fp {
            Some(f) if f.size > 0 => (f.size, f.size_vram),
            _ => {
                let size = base.saturating_add(u64::from(opts.num_ctx) * KV_BYTES_PER_CTX_TOKEN);
                (size, size)
            }
        };
        let desired = if opts.on_gpu() { gpu_vram } else { 0 };
        let mut granted = 0;
        if desired > 0 {
            loop {
                let used: u64 = self.resident.iter().map(|r| r.size_vram).sum();
                let free = limits.vram_bytes.saturating_sub(used);
                if desired <= free {
                    granted = desired;
                    break;
                }
                match self.make_room(req, |r| r.size_vram > 0) {
                    Room::Evicted => {}
                    Room::Wait => return Err(MustWait),
                    Room::Nothing => {
                        granted = free;
                        break;
                    }
                }
            }
        }
        let seq = self.next_seq();
        let expiry = expiry_for(need.keep_alive, now);
        let shared_vram = fp
            .as_ref()
            .and_then(|f| f.size_vram_shared)
            .filter(|_| granted > 0)
            .map(|s| s.min(granted));
        let load_ms = fp
            .as_ref()
            .and_then(|f| f.load_ms)
            .unwrap_or(DEFAULT_LOAD_MS);
        self.resident.push(Resident {
            name: name.to_owned(),
            size,
            size_vram: granted,
            shared_vram,
            context_length: opts.num_ctx,
            opts: Some(opts),
            foreign: false,
            expiry,
            last_used: seq,
            load_id: seq,
            cache: String::new(),
            cache_tokens: 0,
            busy: 0,
            keep_alive: need.keep_alive,
            expiring: false,
            pending_eviction: None,
        });
        Ok(Use {
            load_id: seq,
            loaded: true,
            load_ns: load_ms.saturating_mul(1_000_000),
            context_length: opts.num_ctx,
        })
    }

    fn lru_index(&self, pred: impl Fn(&Resident) -> bool) -> Option<usize> {
        self.resident
            .iter()
            .enumerate()
            .filter(|(_, r)| pred(r))
            .min_by_key(|(_, r)| r.last_used)
            .map(|(i, _)| i)
    }

    /// One eviction step among the residents `candidate` accepts: the least recently used idle one leaves now (like
    /// Ollama's `findRunnerToUnload`, which prefers idle runners); if every candidate is busy, one of them (an already
    /// expiring one, else the least recently used) is marked to leave once idle and the caller must wait.
    ///
    /// The victim order is §4.17's LRU. Ollama 0.40.22 orders idle runners by `ByDurationAndName` (shortest
    /// keep_alive first, then model path); the fake keeps LRU, which only differs when several idle models compete.
    fn make_room(&mut self, req: usize, candidate: impl Fn(&Resident) -> bool) -> Room {
        if let Some(i) = self.lru_index(|r| candidate(r) && r.busy == 0) {
            let r = self.resident.remove(i);
            if r.foreign {
                self.record_foreign(req, &r.name, EvictionKind::LruOrVram);
            }
            return Room::Evicted;
        }
        let Some(i) = self
            .lru_index(|r| candidate(r) && r.expiring)
            .or_else(|| self.lru_index(&candidate))
        else {
            return Room::Nothing;
        };
        let r = &mut self.resident[i];
        r.expiring = true;
        if r.foreign && r.pending_eviction.is_none() {
            r.pending_eviction = Some((req, EvictionKind::LruOrVram));
        }
        Room::Wait
    }

    /// The copy `load_id` of `name` starts serving a generation request (Ollama's `refCount++`).
    pub(super) fn hold(&mut self, name: &str, load_id: u64) {
        if let Some(r) = self.copy_mut(name, load_id) {
            r.busy += 1;
        }
    }

    /// A generation request on the copy `load_id` of `name` ended (completed, failed, or abandoned). When the copy
    /// goes idle it leaves if it was marked to (or the last keep_alive was 0), else its expiry restarts from its
    /// keep_alive, like Ollama's expire timer. Returns whether the copy went idle (a waiting load may proceed).
    pub(super) fn release(&mut self, name: &str, load_id: u64, now: Instant) -> bool {
        let Some(i) = self
            .resident
            .iter()
            .position(|r| r.name == name && r.load_id == load_id)
        else {
            return false;
        };
        let r = &mut self.resident[i];
        r.busy = r.busy.saturating_sub(1);
        if r.busy > 0 {
            return false;
        }
        if r.expiring || r.keep_alive.is_some_and(KeepAlive::is_unload) {
            let r = self.resident.remove(i);
            if r.foreign
                && let Some((req, how)) = r.pending_eviction
            {
                self.record_foreign(req, &r.name, how);
            }
        } else {
            r.expiry = expiry_for(r.keep_alive, now);
        }
        true
    }

    fn copy_mut(&mut self, name: &str, load_id: u64) -> Option<&mut Resident> {
        self.resident
            .iter_mut()
            .find(|r| r.name == name && r.load_id == load_id)
    }

    /// Updates the prefix cache of the resident copy `load_id` of `name` to `after` (`after_tokens` tokens); returns
    /// how many tokens of `prompt` were already cached: all of the cache when `prompt` extends it (the previous
    /// prompt plus reply, like Ollama's KV cache), else the common prefix at 4 characters per token.
    pub(super) fn swap_cache(
        &mut self,
        name: &str,
        load_id: u64,
        prompt: &str,
        after: String,
        after_tokens: u32,
    ) -> u32 {
        let Some(r) = self
            .resident
            .iter_mut()
            .find(|r| r.name == name && r.load_id == load_id)
        else {
            return 0;
        };
        let common = wire::common_prefix_chars(&r.cache, prompt);
        let cached = if common > 0 && common == r.cache.chars().count() {
            r.cache_tokens
        } else {
            u32::try_from(common / 4)
                .unwrap_or(u32::MAX)
                .min(r.cache_tokens)
        };
        r.cache = after;
        r.cache_tokens = after_tokens;
        cached
    }

    /// The scripted reply for a request whose system text is `haystack`: the first `replies` entry whose key occurs
    /// in it, served in order with leading `Delay`s summed; once a list is used up its last non-`Delay` reply repeats.
    /// `None` = no entry matched (the caller serves its default reply).
    pub(super) fn pick_reply(
        &mut self,
        script: &OllamaScript,
        haystack: &str,
    ) -> (Duration, Option<ScriptedReply>) {
        let Some(i) = script
            .replies
            .iter()
            .position(|(key, _)| haystack.contains(key.as_str()))
        else {
            return (Duration::ZERO, None);
        };
        let list = &script.replies[i].1;
        let mut cursor = self.cursors.get(i).copied().unwrap_or(0);
        let mut delay = Duration::ZERO;
        while let Some(reply) = list.get(cursor) {
            cursor += 1;
            match reply {
                ScriptedReply::Delay(d) => delay = delay.saturating_add(*d),
                other => {
                    self.set_cursor(i, cursor);
                    return (delay, Some(other.clone()));
                }
            }
        }
        self.set_cursor(i, cursor);
        let last = list
            .iter()
            .rev()
            .find(|r| !matches!(r, ScriptedReply::Delay(_)))
            .cloned();
        (delay, last)
    }

    fn set_cursor(&mut self, i: usize, cursor: usize) {
        if let Some(c) = self.cursors.get_mut(i) {
            *c = cursor;
        }
    }

    /// `/api/ps` entries.
    pub(super) fn ps(&self, now: Instant) -> Vec<Value> {
        let crowded = self.resident.len() > 1;
        self.resident
            .iter()
            .map(|r| {
                let size_vram = match r.shared_vram {
                    Some(shared) if crowded => shared,
                    _ => r.size_vram,
                };
                let expires_at = match &r.expiry {
                    Expiry::Never => wire::local_time_in(None),
                    Expiry::At(t) => wire::local_time_in(Some(t.saturating_duration_since(now))),
                    Expiry::Shown(s) => s.clone(),
                    Expiry::Default => wire::local_time_in(Some(DEFAULT_KEEP_ALIVE)),
                };
                let info = self.model_info(&r.name);
                let details = details_json(&r.name, info.as_ref(), false);
                json!({
                    "name": r.name,
                    "model": r.name,
                    "size": r.size,
                    "digest": wire::digest_hex(&r.name),
                    "details": details,
                    "expires_at": expires_at,
                    "size_vram": size_vram,
                    "context_length": r.context_length,
                })
            })
            .collect()
    }

    /// Replaces the resident set. An entry that names a resident model of ours (`foreign: false`, same context)
    /// keeps that copy's load options and prefix cache, so a test can re-list our models next to foreign ones.
    pub(super) fn set_loaded(&mut self, models: Vec<FakeLoaded>) {
        let previous = std::mem::take(&mut self.resident);
        for m in models {
            let prev = previous.iter().find(|p| p.name == m.name);
            let resident = self.resident_from(m, prev);
            self.resident.push(resident);
        }
    }

    /// Adds (or replaces by name) one resident model.
    pub(super) fn add_loaded(&mut self, model: FakeLoaded) {
        let prev = self.position(&model.name).map(|i| self.resident.remove(i));
        let resident = self.resident_from(model, prev.as_ref());
        self.resident.push(resident);
    }

    /// Removes a resident model (another client unloaded it, or it expired).
    pub(super) fn remove_loaded(&mut self, name: &str) {
        self.resident.retain(|r| r.name != name);
    }

    /// A resident entry for `m`; an entry naming our resident copy `prev` (same context) keeps that copy's identity,
    /// load options, prefix cache and in-flight requests.
    fn resident_from(&mut self, m: FakeLoaded, prev: Option<&Resident>) -> Resident {
        let keep = prev.filter(|p| {
            !m.foreign && !p.foreign && p.opts.is_some() && p.context_length == m.context_length
        });
        let seq = self.next_seq();
        Resident {
            expiry: match m.expires_at {
                Some(s) => Expiry::Shown(s),
                None => Expiry::Default,
            },
            name: m.name,
            size: m.size,
            size_vram: m.size_vram,
            shared_vram: None,
            context_length: m.context_length,
            opts: keep.and_then(|p| p.opts),
            foreign: m.foreign,
            last_used: seq,
            load_id: keep.map_or(seq, |p| p.load_id),
            cache: keep.map(|p| p.cache.clone()).unwrap_or_default(),
            cache_tokens: keep.map_or(0, |p| p.cache_tokens),
            busy: keep.map_or(0, |p| p.busy),
            keep_alive: keep.and_then(|p| p.keep_alive),
            expiring: false,
            pending_eviction: None,
        }
    }

    /// The server went away: a server that comes back is a new process with nothing loaded.
    pub(super) fn server_gone(&mut self) {
        self.resident.clear();
    }

    pub(super) fn begin_activity(&mut self, name: &str, now: Instant) {
        let a = self.activity.entry(name.to_owned()).or_insert(Activity {
            active: 0,
            last: now,
        });
        a.active += 1;
        a.last = now;
    }

    pub(super) fn end_activity(&mut self, name: &str, now: Instant) {
        if let Some(a) = self.activity.get_mut(name) {
            a.active = a.active.saturating_sub(1);
            a.last = now;
        }
    }

    /// Whether another model generated (or embedded) at any time since `since`.
    pub(super) fn others_busy(&self, name: &str, since: Instant) -> bool {
        self.activity
            .iter()
            .any(|(n, a)| n != name && (a.active > 0 || a.last > since))
    }
}

fn expiry_for(keep_alive: Option<KeepAlive>, now: Instant) -> Expiry {
    match keep_alive {
        None => Expiry::At(now + DEFAULT_KEEP_ALIVE),
        Some(k) => match k.duration() {
            Some(d) => now.checked_add(d).map_or(Expiry::Never, Expiry::At),
            None => Expiry::Never,
        },
    }
}

/// Pullable models when the test did not call `set_registry`: the roles of DESIGN §7.3 with their library sizes.
fn default_registry() -> Vec<FakeModel> {
    let chat = |name: &str, size: u64| FakeModel {
        name: name.to_owned(),
        size,
        capabilities: ["completion", "vision", "tools", "thinking"]
            .map(str::to_owned)
            .to_vec(),
        thinking_values: vec![json!(false), json!(true)],
    };
    vec![
        chat("qwen3.5:9b", 6_600_000_000),
        chat("qwen3.5:4b", 3_324_173_934),
        FakeModel {
            name: "qwen3-embedding:0.6b".to_owned(),
            size: 639_152_592,
            capabilities: vec!["embedding".to_owned()],
            thinking_values: Vec::new(),
        },
        chat("qwen3.6:35b-a3b", 23_000_000_000),
    ]
}

/// Whether `model` is an embedding model (its capabilities say so, or its name does).
pub(super) fn is_embedding(name: &str, model: Option<&FakeModel>) -> bool {
    model.is_some_and(|m| m.capabilities.iter().any(|c| c == "embedding")) || name.contains("embed")
}

/// `qwen3.5:9b` -> `qwen35`, `qwen3-embedding:0.6b` -> `qwen3`, `llama3:8b` -> `llama3`.
pub(super) fn family(name: &str) -> String {
    let base = name.split(':').next().unwrap_or(name);
    let base = base.split('-').next().unwrap_or(base);
    base.replace('.', "")
}

/// `qwen3.5:9b` -> `9B`, `qwen3.6:35b-a3b` -> `35B`; empty when the tag says nothing.
fn parameter_size(name: &str) -> String {
    let tag = name.split(':').nth(1).unwrap_or_default();
    let tag = tag.split('-').next().unwrap_or_default();
    if tag.ends_with('b') && tag[..tag.len() - 1].parse::<f64>().is_ok() {
        tag.to_uppercase()
    } else {
        String::new()
    }
}

pub(super) fn context_length_of(name: &str, model: Option<&FakeModel>) -> u32 {
    if is_embedding(name, model) {
        32_768
    } else {
        262_144
    }
}

pub(super) fn embedding_length_of(name: &str, model: Option<&FakeModel>) -> u32 {
    if is_embedding(name, model) {
        1024
    } else {
        4096
    }
}

/// The `details` object of `/api/tags`, `/api/ps` and `/api/show`.
pub(super) fn details_json(name: &str, model: Option<&FakeModel>, with_lengths: bool) -> Value {
    let fam = family(name);
    let quant = if is_embedding(name, model) {
        "Q8_0"
    } else {
        "Q4_K_M"
    };
    let mut d = json!({
        "parent_model": "",
        "format": "gguf",
        "family": fam,
        "families": [fam],
        "parameter_size": parameter_size(name),
        "quantization_level": quant,
    });
    if with_lengths && let Some(obj) = d.as_object_mut() {
        obj.insert(
            "context_length".into(),
            json!(context_length_of(name, model)),
        );
        obj.insert(
            "embedding_length".into(),
            json!(embedding_length_of(name, model)),
        );
        obj.insert("runner".into(), json!("llamacpp"));
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script() -> OllamaScript {
        OllamaScript {
            models: vec![
                FakeModel {
                    name: "big".into(),
                    size: 5_000,
                    capabilities: vec![],
                    thinking_values: vec![],
                },
                FakeModel {
                    name: "small".into(),
                    size: 1_000,
                    capabilities: vec![],
                    thinking_values: vec![],
                },
            ],
            ..OllamaScript::default()
        }
    }

    fn opts(num_ctx: u32, num_gpu: Option<i64>) -> LoadOpts {
        let mut o = serde_json::Map::new();
        o.insert("num_ctx".into(), json!(num_ctx));
        if let Some(g) = num_gpu {
            o.insert("num_gpu".into(), json!(g));
        }
        LoadOpts::from_options(Some(&Value::Object(o)))
    }

    fn foreign(name: &str, size_vram: u64) -> FakeLoaded {
        FakeLoaded {
            name: name.into(),
            size: 4_000,
            size_vram,
            context_length: 4096,
            expires_at: None,
            foreign: true,
        }
    }

    #[test]
    fn first_use_loads_then_resident_then_reload_on_option_change() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 3,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        let a = st.use_now(0, "small", opts(2048, None), None, lim, now);
        assert!(a.loaded && a.load_ns > 1_000_000_000);
        let b = st.use_now(1, "small", opts(2048, None), None, lim, now);
        assert!(!b.loaded && b.load_ns < 10_000_000);
        assert_eq!(a.load_id, b.load_id);
        let c = st.use_now(2, "small", opts(4096, None), None, lim, now);
        assert!(c.loaded && c.load_id != a.load_id);
        assert_eq!(st.resident.len(), 1);
        assert_eq!(st.resident[0].context_length, 4096);
        assert!(st.evictions.is_empty());
    }

    #[test]
    fn capacity_evicts_least_recently_used_and_records_foreign() {
        let now = Instant::now();
        let mut s = script();
        s.models.push(FakeModel {
            name: "third".into(),
            size: 10,
            capabilities: vec![],
            thinking_values: vec![],
        });
        let lim = Limits {
            max_loaded: 2,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        st.set_loaded(vec![foreign("theirs", 0)]);
        st.use_now(0, "small", opts(2048, Some(0)), None, lim, now);
        // "theirs" is the least recently used: loading a third model evicts it.
        st.use_now(1, "third", opts(2048, Some(0)), None, lim, now);
        assert_eq!(
            st.evictions,
            vec![(1, "theirs".into(), EvictionKind::LruOrVram)]
        );
        let names: Vec<&str> = st.resident.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["small", "third"]);
    }

    #[test]
    fn vram_pressure_evicts_gpu_models_only() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 5,
            vram_bytes: 6_000,
        };
        let mut st = State::new(&s, now);
        st.set_loaded(vec![foreign("theirs", 3_000), foreign("cpu-theirs", 0)]);
        st.set_footprints_for_test(vec![FakeFootprint {
            model: "big".into(),
            num_ctx: 2048,
            size: 6_000,
            size_vram: 5_000,
            ..FakeFootprint::default()
        }]);
        let u = st.use_now(7, "big", opts(2048, None), None, lim, now);
        assert!(u.loaded);
        assert_eq!(
            st.evictions,
            vec![(7, "theirs".into(), EvictionKind::LruOrVram)]
        );
        let big = st
            .resident
            .iter()
            .find(|r| r.name == "big")
            .map(|r| (r.size, r.size_vram));
        assert_eq!(big, Some((6_000, 5_000)));
        assert!(st.resident.iter().any(|r| r.name == "cpu-theirs"));
    }

    #[test]
    fn partial_offload_when_the_gpu_is_too_small() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 3,
            vram_bytes: 3_000,
        };
        let mut st = State::new(&s, now);
        st.use_now(0, "big", opts(0, None), None, lim, now);
        assert_eq!(st.resident[0].size, 5_000);
        assert_eq!(st.resident[0].size_vram, 3_000);
    }

    #[test]
    fn naming_a_foreign_model_is_recorded_and_reloads_when_incompatible() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 3,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        st.set_loaded(vec![foreign("small", 1_000)]);
        // Same context, GPU like the foreign copy: no reload, still foreign.
        let u = st.use_now(0, "small", opts(4096, None), None, lim, now);
        assert!(!u.loaded);
        assert!(st.resident[0].foreign);
        // CPU-pinned request: reload with our options; it is ours afterwards.
        let u = st.use_now(1, "small", opts(4096, Some(0)), None, lim, now);
        assert!(u.loaded);
        assert!(!st.resident[0].foreign);
        assert_eq!(
            st.evictions,
            vec![
                (0, "small".into(), EvictionKind::Reload),
                (1, "small".into(), EvictionKind::Reload)
            ]
        );
        st.set_loaded(vec![foreign("big", 0)]);
        st.unload(2, "big");
        st.unload(3, "missing");
        assert_eq!(
            st.evictions[2],
            (2, "big".into(), EvictionKind::KeepAliveZero)
        );
        assert_eq!(st.evictions.len(), 3);
        assert!(st.resident.is_empty());
    }

    #[test]
    fn keep_alive_expiry_is_lazy_on_tokio_time() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 3,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        st.use_now(
            0,
            "small",
            opts(2048, None),
            Some(KeepAlive::Secs(10.0)),
            lim,
            now,
        );
        st.use_now(
            1,
            "big",
            opts(2048, None),
            Some(KeepAlive::Forever),
            lim,
            now,
        );
        st.purge(now + Duration::from_secs(9));
        assert_eq!(st.resident.len(), 2);
        st.purge(now + Duration::from_secs(10));
        assert_eq!(st.resident.len(), 1);
        st.purge(now + Duration::from_secs(1_000_000));
        assert_eq!(st.resident[0].name, "big");
    }

    #[test]
    fn replies_in_order_with_delays_and_the_last_repeats() {
        let now = Instant::now();
        let mut s = script();
        s.replies = vec![
            (
                "PROMPT-A".into(),
                vec![
                    ScriptedReply::Delay(Duration::from_secs(2)),
                    ScriptedReply::Content("one".into()),
                    ScriptedReply::Content("two".into()),
                ],
            ),
            (String::new(), vec![ScriptedReply::Content("any".into())]),
        ];
        let mut st = State::new(&s, now);
        assert_eq!(
            st.pick_reply(&s, "sys PROMPT-A"),
            (
                Duration::from_secs(2),
                Some(ScriptedReply::Content("one".into()))
            )
        );
        assert_eq!(
            st.pick_reply(&s, "PROMPT-A").1,
            Some(ScriptedReply::Content("two".into()))
        );
        assert_eq!(
            st.pick_reply(&s, "PROMPT-A"),
            (Duration::ZERO, Some(ScriptedReply::Content("two".into())))
        );
        // The empty key matches everything else.
        assert_eq!(
            st.pick_reply(&s, "other").1,
            Some(ScriptedReply::Content("any".into()))
        );
        let mut none = State::new(&script(), now);
        assert_eq!(none.pick_reply(&script(), "x"), (Duration::ZERO, None));
    }

    #[test]
    fn set_loaded_keeps_our_copy_and_names() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 3,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        let u = st.use_now(0, "small", opts(2048, Some(0)), None, lim, now);
        st.set_loaded(vec![
            FakeLoaded {
                name: "small".into(),
                size: 1,
                size_vram: 0,
                context_length: 2048,
                expires_at: Some("2030-01-01T00:00:00Z".into()),
                foreign: false,
            },
            foreign("theirs", 0),
        ]);
        let again = st.use_now(1, "small", opts(2048, Some(0)), None, lim, now);
        assert!(!again.loaded);
        assert_eq!(again.load_id, u.load_id);
        let ps = st.ps(now);
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[1]["name"], "theirs");
        st.remove_loaded("theirs");
        st.add_loaded(foreign("other", 5));
        let names: Vec<&str> = st.resident.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["small", "other"]);
        st.server_gone();
        assert!(st.resident.is_empty());
    }

    #[test]
    fn busy_models_are_never_evicted_and_waits_resume_when_idle() {
        let now = Instant::now();
        let mut s = script();
        s.models.push(FakeModel {
            name: "third".into(),
            size: 10,
            capabilities: vec![],
            thinking_values: vec![],
        });
        let lim = Limits {
            max_loaded: 2,
            vram_bytes: u64::MAX,
        };
        let need = |name| Need {
            name,
            opts: opts(2048, Some(0)),
            keep_alive: Some(KeepAlive::Secs(60.0)),
        };
        let mut st = State::new(&s, now);
        let big = st.use_now(0, "big", opts(2048, Some(0)), None, lim, now);
        let small = st.use_now(1, "small", opts(2048, Some(0)), None, lim, now);
        st.hold("big", big.load_id);
        st.hold("small", small.load_id);
        // Both busy: the load must wait; the least recently used ("big") is marked to leave.
        assert_eq!(st.use_model(2, need("third"), lim, now), Err(MustWait));
        assert!(
            st.resident
                .iter()
                .find(|r| r.name == "big")
                .unwrap()
                .expiring
        );
        assert_eq!(st.resident.len(), 2);
        // A request for a resident model still bypasses the queue, even on the expiring copy.
        assert!(st.use_resident(3, need("small"), now).is_some());
        // Retrying while still busy waits again (no double marking).
        assert_eq!(st.use_model(2, need("third"), lim, now), Err(MustWait));
        assert_eq!(st.resident.iter().filter(|r| r.expiring).count(), 1);
        // "big" goes idle: it leaves at once; the retry loads "third".
        assert!(st.release("big", big.load_id, now));
        assert!(st.position("big").is_none());
        assert!(st.use_model(2, need("third"), lim, now).unwrap().loaded);
        // Idle first: with "small" busy and "third" idle, a new load evicts "third" even though "small" is older.
        let u = st.use_model(4, need("big"), lim, now).unwrap();
        assert!(u.loaded);
        let names: Vec<&str> = st.resident.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["small", "big"]);
        assert!(st.evictions.is_empty());
    }

    #[test]
    fn busy_copies_are_not_purged_and_their_expiry_restarts_when_idle() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 3,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        let ka = Some(KeepAlive::Secs(10.0));
        let u = st.use_now(0, "small", opts(2048, None), ka, lim, now);
        st.hold("small", u.load_id);
        st.purge(now + Duration::from_secs(60));
        assert_eq!(st.resident.len(), 1, "busy: the timer is not running");
        let done = now + Duration::from_secs(60);
        assert!(st.release("small", u.load_id, done));
        st.purge(done + Duration::from_secs(9));
        assert_eq!(st.resident.len(), 1, "the timer restarted at the end");
        st.purge(done + Duration::from_secs(10));
        assert!(st.resident.is_empty());
        // keep_alive 0 on a generating request: the copy leaves when the request ends.
        let u = st.use_now(
            1,
            "small",
            opts(2048, None),
            Some(KeepAlive::Secs(0.0)),
            lim,
            now,
        );
        st.hold("small", u.load_id);
        st.purge(now + Duration::from_secs(1));
        assert_eq!(st.resident.len(), 1);
        st.release("small", u.load_id, now);
        assert!(st.resident.is_empty());
        // Releasing an unknown copy (after a restart) is a no-op.
        assert!(!st.release("small", u.load_id, now));
    }

    #[test]
    fn unload_and_reload_of_a_busy_model_wait_for_it() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 3,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        let u = st.use_now(0, "small", opts(2048, None), None, lim, now);
        st.hold("small", u.load_id);
        // A reload (other num_ctx) waits for the busy copy, which is marked to leave.
        let other = Need {
            name: "small",
            opts: opts(4096, None),
            keep_alive: None,
        };
        assert_eq!(st.use_model(1, other, lim, now), Err(MustWait));
        st.release("small", u.load_id, now);
        assert!(st.use_model(1, other, lim, now).unwrap().loaded);
        // keep_alive:0 on a busy copy: it stays listed until its request ends.
        let u = st.resident[0].load_id;
        st.hold("small", u);
        st.unload(2, "small");
        assert_eq!(st.resident.len(), 1);
        assert!(st.resident[0].expiring);
        st.release("small", u, now);
        assert!(st.resident.is_empty());
    }

    #[test]
    fn a_busy_foreign_victim_is_recorded_when_it_actually_leaves() {
        let now = Instant::now();
        let s = script();
        let lim = Limits {
            max_loaded: 1,
            vram_bytes: u64::MAX,
        };
        let mut st = State::new(&s, now);
        st.set_loaded(vec![foreign("theirs", 0)]);
        // Our request names it with compatible options: served from their copy, recorded as a reload.
        let theirs = Need {
            name: "theirs",
            opts: opts(4096, Some(0)),
            keep_alive: None,
        };
        let u = st.use_resident(0, theirs, now).unwrap();
        st.hold("theirs", u.load_id);
        let ours = Need {
            name: "small",
            opts: opts(2048, Some(0)),
            keep_alive: None,
        };
        assert_eq!(st.use_model(1, ours, lim, now), Err(MustWait));
        assert_eq!(st.use_model(1, ours, lim, now), Err(MustWait));
        assert_eq!(
            st.evictions,
            vec![(0, "theirs".into(), EvictionKind::Reload)]
        );
        st.release("theirs", u.load_id, now);
        assert_eq!(
            st.evictions,
            vec![
                (0, "theirs".into(), EvictionKind::Reload),
                (1, "theirs".into(), EvictionKind::LruOrVram)
            ]
        );
        assert!(st.use_model(1, ours, lim, now).unwrap().loaded);
        // keep_alive:0 for a busy foreign model is recorded at once (the request disturbed it).
        st.set_loaded(vec![foreign("theirs", 0)]);
        let u = st.use_resident(2, theirs, now).unwrap();
        st.hold("theirs", u.load_id);
        st.unload(3, "theirs");
        assert_eq!(
            st.evictions.last(),
            Some(&(3, "theirs".into(), EvictionKind::KeepAliveZero))
        );
        st.release("theirs", u.load_id, now);
        assert_eq!(st.evictions.len(), 4, "no second record when it leaves");
    }

    #[test]
    fn names_and_details() {
        assert_eq!(family("qwen3.5:9b"), "qwen35");
        assert_eq!(family("qwen3-embedding:0.6b"), "qwen3");
        assert_eq!(parameter_size("qwen3.5:9b"), "9B");
        assert_eq!(parameter_size("qwen3-embedding:0.6b"), "0.6B");
        assert_eq!(parameter_size("qwen3.6:35b-a3b"), "35B");
        assert_eq!(parameter_size("llama3"), "");
        let d = details_json("qwen3-embedding:0.6b", None, true);
        assert_eq!(d["quantization_level"], "Q8_0");
        assert_eq!(d["embedding_length"], 1024);
    }

    impl State {
        fn set_footprints_for_test(&mut self, f: Vec<FakeFootprint>) {
            self.footprints = f;
        }

        /// `use_model` that must not wait.
        fn use_now(
            &mut self,
            req: usize,
            name: &str,
            opts: LoadOpts,
            keep_alive: Option<KeepAlive>,
            limits: Limits,
            now: Instant,
        ) -> Use {
            let need = Need {
                name,
                opts,
                keep_alive,
            };
            self.use_model(req, need, limits, now)
                .expect("use_model must not wait here")
        }
    }
}
