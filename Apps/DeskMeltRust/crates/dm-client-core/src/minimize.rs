//! The latest remote minimized state waiting for the viewer's posted UI message. Messages carry a wakeup, not a
//! captured state: several server reports can be drained before Windows delivers the first wakeup.

#[derive(Default)]
pub struct PendingMinimize {
    target: Option<bool>,
}

impl PendingMinimize {
    /// Records every report, even one matching the local window which supersedes an earlier queued change.
    /// Returns whether a UI wakeup needs posting.
    pub fn receive(&mut self, target: bool, local: bool) -> bool {
        self.target = Some(target);
        target != local
    }

    pub fn take(&mut self) -> Option<bool> {
        self.target.take()
    }

    /// A subsequent local user action takes precedence over a queued report.
    pub fn cancel(&mut self) {
        self.target = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_report_wins_before_posted_messages_are_delivered() {
        for (local, reports, expected) in [
            (false, vec![true, false], false),
            (true, vec![false, true], true),
            (false, vec![true, false, true], true),
            (true, vec![false, true, false], false),
        ] {
            let mut pending = PendingMinimize::default();
            let mut wakeups = 0;
            for report in reports {
                wakeups += usize::from(pending.receive(report, local));
            }
            let mut actual = local;
            for _ in 0..wakeups {
                if let Some(target) = pending.take() {
                    actual = target;
                }
            }
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn user_action_cancels_queued_reports_and_future_reports_still_work() {
        let mut pending = PendingMinimize::default();
        assert!(pending.receive(true, false));
        pending.cancel();
        assert_eq!(pending.take(), None);
        assert!(pending.receive(false, true));
        assert_eq!(pending.take(), Some(false));
        assert_eq!(pending.take(), None);
    }
}
