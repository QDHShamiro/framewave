//! Framewave core: the project format, edit operations and undo history.
//! No I/O besides loading/saving JSON, so it runs anywhere (CLI, app, tests).

pub mod anim;
pub mod ease;
pub mod editor;
pub mod model;
pub mod motion;
pub mod ops;
pub mod paint;
pub mod ramp;
pub mod shape;
pub mod summary;
pub mod text_motion;
pub mod validate;

pub use anim::{Anim, Ease, Key};
pub use editor::Editor;
pub use model::*;
pub use motion::{Animate, Loop, LoopStep, Motion, Pose, Step};
pub use ops::{Applied, Op, apply, apply_all, delete_range, delete_ranges, split};
pub use paint::Paint;
pub use ramp::{Ramp, ramp_keep_source};
pub use shape::{ShapeKind, ShapeStyle};
pub use text_motion::{GlyphLook, TextAnim, TextMotion};
pub use validate::{Issue, Level, parse_color, validate};

/// JSON Schema of the project file, for editors and AI agents.
pub fn project_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Project)).expect("schema serializes")
}

/// JSON Schema of a list of edit ops.
pub fn ops_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Vec<Op>)).expect("schema serializes")
}
