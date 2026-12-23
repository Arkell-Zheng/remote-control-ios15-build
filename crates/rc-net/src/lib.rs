pub mod discovery;
pub mod frame;
pub mod net;
pub mod select;

pub use frame::read_msg;

#[cfg(all(test, has_local_stress_matrix))]
#[path = "../../../tools/stress/stress_matrix.rs"]
mod stress_matrix;
