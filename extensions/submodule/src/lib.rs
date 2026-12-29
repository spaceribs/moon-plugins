pub mod config;
pub mod git;
pub mod workspace;

#[cfg(feature = "wasm")]
mod submodule_ext;

#[cfg(feature = "wasm")]
pub use submodule_ext::*;
