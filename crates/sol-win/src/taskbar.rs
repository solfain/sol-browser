//! Taskbar progress state (ITaskbarList3 semantics).

use serde::{Deserialize, Serialize};

/// Taskbar button progress mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TaskbarState {
    /// No progress displayed.
    #[default]
    None,
    /// Marquee/indeterminate pulse.
    Indeterminate,
    /// Determinate green progress.
    Normal,
    /// Red error state.
    Error,
    /// Yellow paused state.
    Paused,
}

/// Determinate progress payload for the taskbar button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskbarProgress {
    pub state: TaskbarState,
    pub current: u32,
    pub total: u32,
}

impl TaskbarProgress {
    /// Progress with clamped values; `None` state when the ratio is invalid.
    pub fn new(current: u32, total: u32) -> Self {
        let state = if total == 0 || current > total {
            TaskbarState::None
        } else {
            TaskbarState::Normal
        };
        Self {
            state,
            current,
            total,
        }
    }

    /// The completed ratio in `0.0..=1.0`.
    pub fn ratio(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.current as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn clamps_and_classifies() {
        let ok = TaskbarProgress::new(50, 100);
        assert_eq!(ok.state, TaskbarState::Normal);
        assert!((ok.ratio() - 0.5).abs() < f32::EPSILON);
        assert_eq!(TaskbarProgress::new(200, 100).state, TaskbarState::None);
        assert_eq!(TaskbarProgress::new(1, 0).state, TaskbarState::None);
    }
}
