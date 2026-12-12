//! Multi-endpoint preset models, snapshot/restore, and trait-abstracted enforcement engine.

mod backend;
mod engine;
mod model;
#[cfg(test)]
mod tests;

pub use engine::{PresetEngine, PresetSnapshot};
pub use model::{
    AppLoopbackRule, AppRouteRule, AppVolumeRule, EndpointTarget, Preset, PresetConfig,
};
