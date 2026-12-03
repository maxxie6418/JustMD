pub mod comparison;
pub mod disk;
pub mod document;
mod markdown;
pub mod storage;

pub fn name() -> &'static str {
    env!("CARGO_PKG_NAME")
}
