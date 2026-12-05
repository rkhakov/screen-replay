//! Recording state machine: pure inputs -> outputs, no I/O.
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecState {
    NoTarget,
    Ready,
    Recording,
    Tail { until: Duration },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    TargetFound,
    TargetLost,
    StartPressed { now: Duration },
    StopPressed { now: Duration },
    SampleWritten { pts: Duration },
    NextPresetPressed,
    ResizeSettled,
    Minimized(bool),
    FileFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    PresetFound,
    SwitchBlocked,
    Minimized,
    WindowClosed,
    ResizeRestart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    StartPipeline,
    StopPipeline,
    RestartPipeline,
    BeginFile,
    EndFile,
    RetrySearch,
    SwitchToNextPreset,
    Notify(NoticeKind),
}

#[derive(Debug, Clone)]
pub struct Recorder {
    state: RecState,
    pre_roll: Duration,
    post_roll: Duration,
    pipeline_running: bool,
    resize_deferred: bool,
}

impl Recorder {
    pub fn new(pre_roll: Duration, post_roll: Duration) -> Self {
        Self {
            state: RecState::NoTarget,
            pre_roll,
            post_roll,
            pipeline_running: false,
            resize_deferred: false,
        }
    }

    pub fn state(&self) -> RecState {
        self.state
    }

    fn buffering(&self) -> bool {
        !self.pre_roll.is_zero()
    }

    fn start_pipeline(&mut self, out: &mut Vec<Output>) {
        if !self.pipeline_running {
            self.pipeline_running = true;
            out.push(Output::StartPipeline);
        }
    }

    fn stop_pipeline(&mut self, out: &mut Vec<Output>) {
        if self.pipeline_running {
            self.pipeline_running = false;
            out.push(Output::StopPipeline);
        }
    }

    /// Common tail after a file ended (or failed): back to Ready, release the
    /// pipeline when there is no pre-roll, apply a deferred resize.
    fn file_ended(&mut self, out: &mut Vec<Output>) {
        self.state = RecState::Ready;
        if !self.buffering() {
            self.stop_pipeline(out);
        }
        if std::mem::take(&mut self.resize_deferred) && self.buffering() {
            out.push(Output::RestartPipeline);
            out.push(Output::Notify(NoticeKind::ResizeRestart));
        }
    }

    pub fn handle(&mut self, i: Input) -> Vec<Output> {
        use RecState::*;
        let mut out = Vec::new();
        match (self.state, i) {
            (NoTarget, Input::TargetFound) => {
                if self.buffering() {
                    self.start_pipeline(&mut out);
                }
                out.push(Output::Notify(NoticeKind::PresetFound));
                self.state = Ready;
            }
            (NoTarget, Input::StartPressed { .. }) => out.push(Output::RetrySearch),
            (Ready, Input::StartPressed { .. }) => {
                self.start_pipeline(&mut out);
                out.push(Output::BeginFile);
                self.state = Recording;
            }
            (Ready, Input::ResizeSettled) => {
                if self.buffering() {
                    out.push(Output::RestartPipeline);
                    out.push(Output::Notify(NoticeKind::ResizeRestart));
                }
            }
            (Recording, Input::StopPressed { now }) => {
                if self.post_roll.is_zero() {
                    out.push(Output::EndFile);
                    self.file_ended(&mut out);
                } else {
                    self.state = Tail {
                        until: now + self.post_roll,
                    };
                }
            }
            (Tail { until }, Input::SampleWritten { pts }) if pts >= until => {
                out.push(Output::EndFile);
                self.file_ended(&mut out);
            }
            (Recording | Tail { .. }, Input::FileFailed) => self.file_ended(&mut out),
            (Recording | Tail { .. }, Input::ResizeSettled) => self.resize_deferred = true,
            (Recording | Tail { .. }, Input::NextPresetPressed) => {
                out.push(Output::Notify(NoticeKind::SwitchBlocked))
            }
            (Ready | NoTarget, Input::NextPresetPressed) => {
                self.stop_pipeline(&mut out);
                out.push(Output::SwitchToNextPreset);
                self.state = NoTarget;
            }
            (Ready | Recording | Tail { .. }, Input::TargetLost) => {
                if matches!(self.state, Recording | Tail { .. }) {
                    out.push(Output::EndFile);
                }
                self.stop_pipeline(&mut out);
                self.resize_deferred = false;
                out.push(Output::Notify(NoticeKind::WindowClosed));
                self.state = NoTarget;
            }
            (Ready | Recording | Tail { .. }, Input::Minimized(true)) => {
                out.push(Output::Notify(NoticeKind::Minimized))
            }
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Input::*;
    use NoticeKind::{PresetFound, ResizeRestart, SwitchBlocked, WindowClosed};
    use Output::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// pre_roll 5s, post_roll 3s
    fn rec() -> Recorder {
        Recorder::new(s(5), s(3))
    }

    fn ready(r: &mut Recorder) {
        r.handle(TargetFound);
        assert_eq!(r.state(), RecState::Ready);
    }

    fn recording(r: &mut Recorder) {
        ready(r);
        r.handle(StartPressed { now: s(10) });
        assert_eq!(r.state(), RecState::Recording);
    }

    #[test]
    fn no_target_found_with_pre_roll_starts_pipeline() {
        let mut r = rec();
        assert_eq!(
            r.handle(TargetFound),
            vec![StartPipeline, Notify(PresetFound)]
        );
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn no_target_found_without_pre_roll_no_pipeline() {
        let mut r = Recorder::new(s(0), s(3));
        assert_eq!(r.handle(TargetFound), vec![Notify(PresetFound)]);
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn no_target_start_retries_search() {
        let mut r = rec();
        assert_eq!(r.handle(StartPressed { now: s(1) }), vec![RetrySearch]);
        assert_eq!(r.state(), RecState::NoTarget);
    }

    #[test]
    fn ready_start_begins_file() {
        let mut r = rec();
        ready(&mut r);
        assert_eq!(r.handle(StartPressed { now: s(10) }), vec![BeginFile]);
        assert_eq!(r.state(), RecState::Recording);
    }

    #[test]
    fn zero_pre_roll_no_pipeline_until_start() {
        let mut r = Recorder::new(s(0), s(3));
        r.handle(TargetFound);
        assert_eq!(
            r.handle(StartPressed { now: s(1) }),
            vec![StartPipeline, BeginFile]
        );
        assert_eq!(r.state(), RecState::Recording);
    }

    #[test]
    fn ready_resize_restarts_pipeline() {
        let mut r = rec();
        ready(&mut r);
        assert_eq!(
            r.handle(ResizeSettled),
            vec![RestartPipeline, Notify(ResizeRestart)]
        );
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn ready_resize_zero_pre_roll_silent() {
        let mut r = Recorder::new(s(0), s(3));
        ready(&mut r);
        assert_eq!(r.handle(ResizeSettled), vec![]);
    }

    #[test]
    fn recording_stop_enters_tail() {
        let mut r = rec();
        recording(&mut r);
        assert_eq!(r.handle(StopPressed { now: s(20) }), vec![]);
        assert_eq!(r.state(), RecState::Tail { until: s(23) });
    }

    #[test]
    fn zero_post_roll_ends_immediately() {
        let mut r = Recorder::new(s(5), s(0));
        recording(&mut r);
        assert_eq!(r.handle(StopPressed { now: s(20) }), vec![EndFile]);
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn zero_post_roll_zero_pre_roll_stops_pipeline() {
        let mut r = Recorder::new(s(0), s(0));
        recording(&mut r);
        assert_eq!(
            r.handle(StopPressed { now: s(20) }),
            vec![EndFile, StopPipeline]
        );
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn tail_ends_on_sample_at_until() {
        let mut r = rec();
        recording(&mut r);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(r.handle(SampleWritten { pts: s(22) }), vec![]);
        assert_eq!(r.state(), RecState::Tail { until: s(23) });
        assert_eq!(r.handle(SampleWritten { pts: s(23) }), vec![EndFile]);
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn tail_end_zero_pre_roll_stops_pipeline() {
        let mut r = Recorder::new(s(0), s(3));
        recording(&mut r);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(
            r.handle(SampleWritten { pts: s(25) }),
            vec![EndFile, StopPipeline]
        );
    }

    #[test]
    fn sample_written_while_recording_ignored() {
        let mut r = rec();
        recording(&mut r);
        assert_eq!(r.handle(SampleWritten { pts: s(99) }), vec![]);
        assert_eq!(r.state(), RecState::Recording);
    }

    #[test]
    fn recording_resize_deferred_state_unchanged() {
        let mut r = rec();
        recording(&mut r);
        assert_eq!(r.handle(ResizeSettled), vec![]);
        assert_eq!(r.state(), RecState::Recording);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(r.handle(ResizeSettled), vec![]);
        assert_eq!(r.state(), RecState::Tail { until: s(23) });
    }

    #[test]
    fn resize_during_recording_deferred_until_end() {
        let mut r = rec();
        recording(&mut r);
        r.handle(ResizeSettled);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(
            r.handle(SampleWritten { pts: s(23) }),
            vec![EndFile, RestartPipeline, Notify(ResizeRestart)]
        );
        assert_eq!(r.state(), RecState::Ready);
        // flag consumed
        assert_eq!(r.handle(StartPressed { now: s(30) }), vec![BeginFile]);
        r.handle(StopPressed { now: s(31) });
        assert_eq!(r.handle(SampleWritten { pts: s(40) }), vec![EndFile]);
    }

    #[test]
    fn resize_deferred_zero_post_roll_applies_at_stop() {
        let mut r = Recorder::new(s(5), s(0));
        recording(&mut r);
        r.handle(ResizeSettled);
        assert_eq!(
            r.handle(StopPressed { now: s(20) }),
            vec![EndFile, RestartPipeline, Notify(ResizeRestart)]
        );
    }

    #[test]
    fn resize_deferred_zero_pre_roll_silent() {
        let mut r = Recorder::new(s(0), s(0));
        recording(&mut r);
        r.handle(ResizeSettled);
        assert_eq!(
            r.handle(StopPressed { now: s(20) }),
            vec![EndFile, StopPipeline]
        );
    }

    #[test]
    fn next_preset_blocked_while_recording_or_tail() {
        let mut r = rec();
        recording(&mut r);
        assert_eq!(r.handle(NextPresetPressed), vec![Notify(SwitchBlocked)]);
        assert_eq!(r.state(), RecState::Recording);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(r.handle(NextPresetPressed), vec![Notify(SwitchBlocked)]);
        assert_eq!(r.state(), RecState::Tail { until: s(23) });
    }

    #[test]
    fn next_preset_when_ready_stops_pipeline_and_switches() {
        let mut r = rec();
        ready(&mut r);
        assert_eq!(
            r.handle(NextPresetPressed),
            vec![StopPipeline, SwitchToNextPreset]
        );
        assert_eq!(r.state(), RecState::NoTarget);
    }

    #[test]
    fn next_preset_when_ready_zero_pre_roll_no_stop() {
        let mut r = Recorder::new(s(0), s(3));
        ready(&mut r);
        assert_eq!(r.handle(NextPresetPressed), vec![SwitchToNextPreset]);
        assert_eq!(r.state(), RecState::NoTarget);
    }

    #[test]
    fn next_preset_when_no_target_switches() {
        let mut r = rec();
        assert_eq!(r.handle(NextPresetPressed), vec![SwitchToNextPreset]);
        assert_eq!(r.state(), RecState::NoTarget);
    }

    #[test]
    fn target_lost_when_ready() {
        let mut r = rec();
        ready(&mut r);
        assert_eq!(
            r.handle(TargetLost),
            vec![StopPipeline, Notify(WindowClosed)]
        );
        assert_eq!(r.state(), RecState::NoTarget);
    }

    #[test]
    fn target_lost_when_ready_zero_pre_roll() {
        let mut r = Recorder::new(s(0), s(3));
        ready(&mut r);
        assert_eq!(r.handle(TargetLost), vec![Notify(WindowClosed)]);
    }

    #[test]
    fn target_lost_while_recording() {
        let mut r = rec();
        recording(&mut r);
        assert_eq!(
            r.handle(TargetLost),
            vec![EndFile, StopPipeline, Notify(WindowClosed)]
        );
        assert_eq!(r.state(), RecState::NoTarget);
    }

    #[test]
    fn target_lost_while_recording_zero_pre_roll() {
        let mut r = Recorder::new(s(0), s(3));
        recording(&mut r);
        assert_eq!(
            r.handle(TargetLost),
            vec![EndFile, StopPipeline, Notify(WindowClosed)]
        );
    }

    #[test]
    fn target_lost_during_tail() {
        let mut r = rec();
        recording(&mut r);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(
            r.handle(TargetLost),
            vec![EndFile, StopPipeline, Notify(WindowClosed)]
        );
        assert_eq!(r.state(), RecState::NoTarget);
    }

    #[test]
    fn target_lost_when_no_target_ignored() {
        let mut r = rec();
        assert_eq!(r.handle(TargetLost), vec![]);
    }

    #[test]
    fn target_lost_clears_deferred_resize() {
        let mut r = rec();
        recording(&mut r);
        r.handle(ResizeSettled);
        r.handle(TargetLost);
        r.handle(TargetFound);
        r.handle(StartPressed { now: s(50) });
        r.handle(StopPressed { now: s(51) });
        assert_eq!(r.handle(SampleWritten { pts: s(60) }), vec![EndFile]);
    }

    #[test]
    fn minimized_true_notifies_in_bound_states() {
        let mut r = rec();
        ready(&mut r);
        assert_eq!(
            r.handle(Input::Minimized(true)),
            vec![Notify(NoticeKind::Minimized)]
        );
        r.handle(StartPressed { now: s(1) });
        assert_eq!(
            r.handle(Input::Minimized(true)),
            vec![Notify(NoticeKind::Minimized)]
        );
        r.handle(StopPressed { now: s(2) });
        assert_eq!(
            r.handle(Input::Minimized(true)),
            vec![Notify(NoticeKind::Minimized)]
        );
        assert_eq!(r.state(), RecState::Tail { until: s(5) });
    }

    #[test]
    fn minimized_ignored_without_target_and_when_false() {
        let mut r = rec();
        assert_eq!(r.handle(Input::Minimized(true)), vec![]);
        ready(&mut r);
        assert_eq!(r.handle(Input::Minimized(false)), vec![]);
    }

    #[test]
    fn double_start_ignored() {
        let mut r = rec();
        recording(&mut r);
        assert_eq!(r.handle(StartPressed { now: s(11) }), vec![]);
        assert_eq!(r.state(), RecState::Recording);
    }

    #[test]
    fn stop_when_ready_ignored() {
        let mut r = rec();
        ready(&mut r);
        assert_eq!(r.handle(StopPressed { now: s(1) }), vec![]);
        assert_eq!(r.state(), RecState::Ready);
        let mut n = rec();
        assert_eq!(n.handle(StopPressed { now: s(1) }), vec![]);
    }

    #[test]
    fn start_during_tail_ignored() {
        let mut r = rec();
        recording(&mut r);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(r.handle(StartPressed { now: s(21) }), vec![]);
        assert_eq!(r.state(), RecState::Tail { until: s(23) });
    }

    #[test]
    fn target_found_outside_no_target_ignored() {
        let mut r = rec();
        ready(&mut r);
        assert_eq!(r.handle(TargetFound), vec![]);
        r.handle(StartPressed { now: s(1) });
        assert_eq!(r.handle(TargetFound), vec![]);
        assert_eq!(r.state(), RecState::Recording);
    }

    #[test]
    fn resize_when_no_target_ignored() {
        let mut r = rec();
        assert_eq!(r.handle(ResizeSettled), vec![]);
    }

    #[test]
    fn file_failed_while_recording() {
        let mut r = rec();
        recording(&mut r);
        assert_eq!(r.handle(FileFailed), vec![]);
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn file_failed_zero_pre_roll_stops_pipeline() {
        let mut r = Recorder::new(s(0), s(3));
        recording(&mut r);
        assert_eq!(r.handle(FileFailed), vec![StopPipeline]);
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn file_failed_during_tail_applies_deferred_resize() {
        let mut r = rec();
        recording(&mut r);
        r.handle(ResizeSettled);
        r.handle(StopPressed { now: s(20) });
        assert_eq!(
            r.handle(FileFailed),
            vec![RestartPipeline, Notify(ResizeRestart)]
        );
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn file_failed_ignored_in_other_states() {
        let mut r = rec();
        assert_eq!(r.handle(FileFailed), vec![]);
        ready(&mut r);
        assert_eq!(r.handle(FileFailed), vec![]);
        assert_eq!(r.state(), RecState::Ready);
    }

    #[test]
    fn can_record_again_after_end() {
        let mut r = Recorder::new(s(0), s(0));
        recording(&mut r);
        r.handle(StopPressed { now: s(2) });
        assert_eq!(
            r.handle(StartPressed { now: s(3) }),
            vec![StartPipeline, BeginFile]
        );
    }
}
