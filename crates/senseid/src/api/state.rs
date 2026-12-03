use gateway::Gateway;
use sensei_engine::tasks::queue::TaskQueue;
use sensei_model::model::events::StateEvent;
use sensei_store::pg_store::PgStore;
use std::sync::Arc;
use tokio::sync::broadcast;

pub struct SharedState {
    pub pg: PgStore,
    pub task_queue: Arc<TaskQueue>,
    pub gateway: Arc<Gateway>,
    pub event_tx: broadcast::Sender<StateEvent>,
    /// Active release toggles (#549). Loaded once at boot from the signed
    /// manifest; the toggle middleware reads it per request.
    pub toggles: Arc<sensei_engine::toggles::ToggleState>,
    /// Per-adapter capture-watchdog circuit-breaker state (in-memory; resets on restart).
    pub breaker: std::sync::Arc<sensei_engine::assistants::BreakerMap>,
    /// On-demand model-provisioning service (sensei-owned; downloads via the
    /// Ollama registry). `Some` only in an `embedded-llama-cpp` build on the
    /// default instance (see [`sensei_engine::gateway_setup::init::init_gateway`]); `None`
    /// otherwise — the provisioning HTTP handlers report "not available in this
    /// build" then. The
    /// [`ModelProvisioning`](sensei_engine::gateway_setup::provisioning::ModelProvisioning)
    /// type is present in every build (its deps — `local-engine`'s resolvers +
    /// `kernel::ReadinessProbe` — are non-optional); only its construction is
    /// feature-gated, so the field type is unconditional.
    pub provisioning: Option<Arc<sensei_engine::gateway_setup::provisioning::ModelProvisioning>>,
    /// Diagram payloads already computed, keyed by question AND by the
    /// workspace's graph version (#233).
    ///
    /// In-memory and lost on restart, which is the right trade: every entry is
    /// reproducible from the database, and persisting it would add a staleness
    /// question the version key exists to remove. 64 payloads — three grains
    /// times a handful of edge-kind combinations across the workspaces anyone has
    /// open at once, and a large one is hundreds of kilobytes of JSON.
    pub diagrams: Arc<crate::api::diagram_cache::DiagramCache>,
    /// Tracker integrations: per-tracker locks, the secret store, the transport
    /// factory. Production pieces by default (`TrackerRuntime::default`).
    pub trackers: Arc<sensei_engine::tracker::runtime::TrackerRuntime>,
    /// Framed SSE hub: recent-frame rings + re-broadcast channels behind the
    /// raw event/task broadcasts (uniform envelope, cursor replay).
    pub streams: crate::api::stream::StreamHub,
}

pub type AppState = Arc<SharedState>;
