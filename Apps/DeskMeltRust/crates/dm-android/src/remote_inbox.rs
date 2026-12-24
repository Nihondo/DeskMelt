//! What the server pushes at the app, kept until Kotlin takes it over (A-33): the server's clipboard and its
//! notifications. The connection thread puts them in a [`RemoteInbox`] and the snapshot's `clipboard_seq` /
//! `notification_seq` tell the app to take them (the same shape as `auto_open_seq`).

use dm_core::clipboard::{PNG, TEXT};
use dm_protocol::{ClipboardContent, ClipboardRepresentation};

/// The server's clipboard as far as Android can hold it: plain text and a PNG (the pasteboard's RTF and TIFF have no
/// counterpart in `ClipData`; the plain text and PNG are sent alongside them).
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct ClipboardPayload {
    pub text: Option<String>,
    pub png: Option<Vec<u8>>,
}

/// A notification of the server, with the app's icon (PNG) when it is known.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RemoteNotificationItem {
    pub id: u32,
    pub app_id: Option<String>,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub server_name: String,
    pub icon_png: Option<Vec<u8>>,
}

/// What came of a window picture asked for (A-34): the PNG, or why there is none. `name` is what the window was called when
/// it was asked for (the picture's file is named after it).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PictureResult {
    /// The wire request ID of the picture this answers (`Session::request_window_picture` returned it).
    pub request_id: u32,
    /// The app's attempt this answers (the `attempt` given to `Session::request_window_picture`): the app takes it only while
    /// that attempt is still its latest, because a cancel and a new request can come between taking it and acting on it
    /// (review of 88e8c73..c31532d, R5 / R7).
    pub attempt: u32,
    pub name: String,
    pub png: Option<Vec<u8>>,
    pub error: Option<String>,
}

/// The most notifications kept while the app does not take them (it is in the background and not polling).
const MAX_PENDING_NOTIFICATIONS: usize = 32;

/// The server's clipboard as the app writes it to its own, or `None` when it holds neither text nor a picture.
pub(crate) fn payload_from_content(content: &ClipboardContent) -> Option<ClipboardPayload> {
    let find = |uti: &str| content.representations.iter().find(|representation| representation.uti == uti);
    let text = find(TEXT).and_then(|representation| String::from_utf8(representation.data.clone()).ok()).filter(|text| !text.is_empty());
    let png = find(PNG).map(|representation| representation.data.clone()).filter(|data| !data.is_empty());
    if text.is_none() && png.is_none() {
        return None;
    }
    Some(ClipboardPayload { text, png })
}

/// What the user pasted as the clipboard to send, or `None` when there is nothing or it is over the protocol's limit.
pub(crate) fn content_from_payload(text: Option<String>, png: Option<Vec<u8>>) -> Option<ClipboardContent> {
    let mut representations = Vec::new();
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        representations.push(ClipboardRepresentation { uti: TEXT.to_string(), data: text.into_bytes() });
    }
    if let Some(png) = png.filter(|png| !png.is_empty()) {
        representations.push(ClipboardRepresentation { uti: PNG.to_string(), data: png });
    }
    let size: usize = representations.iter().map(|representation| representation.data.len()).sum();
    if representations.is_empty() || size > ClipboardContent::MAX_BYTES {
        return None;
    }
    Some(ClipboardContent { representations })
}

#[derive(Default)]
pub(crate) struct RemoteInbox {
    clipboard: Option<ClipboardPayload>,
    clipboard_seq: u32,
    notifications: Vec<RemoteNotificationItem>,
    notification_seq: u32,
    opened_seq: u32,
    opened_window: Option<u32>,
    /// The request ID of the picture the app waits for, with the app's attempt that asked for it. It is set in the same
    /// driver call that sends the request, so its answer never comes before it (A-62 stage 6: Kotlin's `PictureWait` kept
    /// early answers for that).
    awaited_picture: Option<(u32, u32)>,
    /// The latest attempt the app asked or cancelled with: an older request that reaches the driver later (the app's
    /// requests run on a pool of threads) does not take the wait back.
    picture_attempt: u32,
    /// The answer to it, until the app takes it.
    picture: Option<PictureResult>,
    picture_seq: u32,
}

impl RemoteInbox {
    /// The server's clipboard changed: only the latest is kept.
    pub(crate) fn put_clipboard(&mut self, content: &ClipboardContent) {
        if let Some(payload) = payload_from_content(content) {
            self.clipboard = Some(payload);
            self.clipboard_seq = self.clipboard_seq.wrapping_add(1);
        }
    }

    pub(crate) fn take_clipboard(&mut self) -> Option<ClipboardPayload> {
        self.clipboard.take()
    }

    pub(crate) fn put_notification(&mut self, item: RemoteNotificationItem) {
        self.notifications.push(item);
        if self.notifications.len() > MAX_PENDING_NOTIFICATIONS {
            self.notifications.remove(0);
        }
        self.notification_seq = self.notification_seq.wrapping_add(1);
    }

    pub(crate) fn take_notifications(&mut self) -> Vec<RemoteNotificationItem> {
        std::mem::take(&mut self.notifications)
    }

    /// The app's `attempt` waits for the picture of `request_id` now (`None`: the request could not be made); an earlier wait
    /// is over and its answer, if it came, is dropped. An attempt older than one already seen changes nothing.
    pub(crate) fn await_picture(&mut self, attempt: u32, request_id: Option<u32>) {
        if attempt < self.picture_attempt {
            return;
        }
        self.picture_attempt = attempt;
        self.awaited_picture = request_id.map(|request_id| (request_id, attempt));
        self.picture = None;
    }

    /// The user stopped waiting (`attempt` is the app's attempt after the cancel): no answer is taken (the transfer goes on
    /// and is dropped, as on the iPad).
    pub(crate) fn cancel_picture(&mut self, attempt: u32) {
        self.await_picture(attempt, None);
    }

    /// A picture asked for arrived, or failed: kept when it is the one waited for (the wait is over then), dropped otherwise.
    pub(crate) fn put_picture(&mut self, mut result: PictureResult) {
        let Some((request_id, attempt)) = self.awaited_picture else {
            return;
        };
        if request_id != result.request_id {
            return;
        }
        result.attempt = attempt;
        self.awaited_picture = None;
        self.picture = Some(result);
        self.picture_seq = self.picture_seq.wrapping_add(1);
    }

    /// The answer waited for, once.
    pub(crate) fn take_picture(&mut self) -> Option<PictureResult> {
        self.picture.take()
    }

    pub(crate) fn picture_seq(&self) -> u32 {
        self.picture_seq
    }

    /// The server answered the tap on a notification with the window to show (or none), or the user's operation brought up a
    /// window of its own there (G-100): either goes on the stage.
    pub(crate) fn put_opened(&mut self, window_id: Option<u32>) {
        self.opened_seq = self.opened_seq.wrapping_add(1);
        self.opened_window = window_id;
    }

    /// (count, the latest window) of the answers to taps on notifications.
    pub(crate) fn opened(&self) -> (u32, Option<u32>) {
        (self.opened_seq, self.opened_window)
    }

    pub(crate) fn seqs(&self) -> (u32, u32) {
        (self.clipboard_seq, self.notification_seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn representation(uti: &str, data: &[u8]) -> ClipboardRepresentation {
        ClipboardRepresentation { uti: uti.to_string(), data: data.to_vec() }
    }

    fn item(id: u32) -> RemoteNotificationItem {
        RemoteNotificationItem { id, app_id: None, app_name: "Mail".into(), title: "t".into(), body: "b".into(), server_name: "Mac".into(), icon_png: None }
    }

    #[test]
    fn text_and_picture_are_taken_and_rtf_or_tiff_alone_is_not() {
        let both = ClipboardContent { representations: vec![representation(TEXT, "héllo".as_bytes()), representation("public.rtf", b"{\\rtf1}"), representation(PNG, &[1, 2, 3])] };
        assert_eq!(payload_from_content(&both), Some(ClipboardPayload { text: Some("héllo".into()), png: Some(vec![1, 2, 3]) }));
        let rtf_only = ClipboardContent { representations: vec![representation("public.rtf", b"{\\rtf1}"), representation("public.tiff", &[9])] };
        assert_eq!(payload_from_content(&rtf_only), None);
        let broken_text = ClipboardContent { representations: vec![representation(TEXT, &[0xff, 0xfe])] };
        assert_eq!(payload_from_content(&broken_text), None);
    }

    #[test]
    fn a_pasted_clipboard_becomes_text_and_png_and_stays_within_the_limit() {
        let content = content_from_payload(Some("a".into()), Some(vec![7])).unwrap();
        assert_eq!(content.representations, vec![representation(TEXT, b"a"), representation(PNG, &[7])]);
        assert_eq!(content_from_payload(Some(String::new()), None), None);
        assert_eq!(content_from_payload(None, Some(vec![0; ClipboardContent::MAX_BYTES + 1])), None);
        assert!(content_from_payload(None, Some(vec![0; ClipboardContent::MAX_BYTES])).is_some());
    }

    #[test]
    fn the_inbox_keeps_the_latest_clipboard_and_the_newest_notifications_until_taken() {
        let mut inbox = RemoteInbox::default();
        assert_eq!(inbox.seqs(), (0, 0));
        inbox.put_clipboard(&ClipboardContent { representations: vec![representation(TEXT, b"one")] });
        inbox.put_clipboard(&ClipboardContent { representations: vec![representation(TEXT, b"two")] });
        // An unusable clipboard changes nothing.
        inbox.put_clipboard(&ClipboardContent { representations: vec![representation("public.rtf", b"x")] });
        assert_eq!(inbox.seqs().0, 2);
        assert_eq!(inbox.take_clipboard().unwrap().text.as_deref(), Some("two"));
        assert_eq!(inbox.take_clipboard(), None);

        for id in 0..40 {
            inbox.put_notification(item(id));
        }
        assert_eq!(inbox.seqs().1, 40);
        let taken = inbox.take_notifications();
        assert_eq!(taken.len(), MAX_PENDING_NOTIFICATIONS);
        assert_eq!(taken.first().map(|n| n.id), Some(8));
        assert!(inbox.take_notifications().is_empty());

        assert_eq!(inbox.opened(), (0, None));
        inbox.put_opened(Some(5));
        inbox.put_opened(None);
        assert_eq!(inbox.opened(), (2, None));

        let answer = |request_id: u32| PictureResult { request_id, attempt: 0, name: "Notes".into(), png: Some(vec![1]), error: None };
        assert_eq!(inbox.picture_seq(), 0);
        // An answer nobody waits for is dropped.
        inbox.put_picture(answer(1));
        assert_eq!((inbox.picture_seq(), inbox.take_picture()), (0, None));
        inbox.await_picture(1, Some(2));
        inbox.put_picture(answer(2));
        assert_eq!(inbox.picture_seq(), 1);
        let taken = inbox.take_picture().unwrap();
        assert_eq!((taken.name.as_str(), taken.attempt), ("Notes", 1));
        assert_eq!(inbox.take_picture(), None);
        // R6 (review of 2026-11-24): the answer of a request the user stopped waiting for does not take the place of the one
        // waited for, before or after it.
        inbox.await_picture(2, Some(3));
        inbox.await_picture(3, Some(4));
        inbox.put_picture(answer(3));
        inbox.put_picture(answer(4));
        inbox.put_picture(answer(3));
        assert_eq!(inbox.take_picture().map(|picture| (picture.request_id, picture.attempt)), Some((4, 3)));
        assert_eq!(inbox.picture_seq(), 2);
        // A cancel drops the wait, and an answer that already came.
        inbox.await_picture(4, Some(5));
        inbox.cancel_picture(5);
        inbox.put_picture(answer(5));
        assert_eq!(inbox.take_picture(), None);
        inbox.await_picture(6, Some(6));
        inbox.put_picture(answer(6));
        inbox.cancel_picture(7);
        assert_eq!(inbox.take_picture(), None);
    }

    /// Review of 88e8c73..c31532d (R5 / R7): the app's requests and cancels run on other threads than its taking of the
    /// answer, so the attempt goes with the wait and its answer.
    #[test]
    fn a_picture_answers_only_the_attempt_that_asked_for_it() {
        let answer = |request_id: u32| PictureResult { request_id, attempt: 0, name: "Notes".into(), png: Some(vec![1]), error: None };
        let mut inbox = RemoteInbox::default();
        // A's answer is taken; the user then cancels and asks for B. A's answer says attempt 1, so the app, now at attempt 3,
        // drops it, and B's answer is the one it shows.
        inbox.await_picture(1, Some(10));
        inbox.put_picture(answer(10));
        let first = inbox.take_picture().unwrap();
        inbox.cancel_picture(2);
        inbox.await_picture(3, Some(11));
        assert_eq!(first.attempt, 1);
        inbox.put_picture(answer(11));
        assert_eq!(inbox.take_picture().map(|picture| (picture.request_id, picture.attempt)), Some((11, 3)));

        // A request that reaches the driver after a cancel, or after a newer request, does not take the wait back.
        inbox.await_picture(5, Some(20));
        inbox.cancel_picture(6);
        inbox.await_picture(5, Some(21));
        inbox.put_picture(answer(21));
        assert_eq!(inbox.take_picture(), None);
        inbox.await_picture(8, Some(30));
        inbox.await_picture(7, Some(31));
        inbox.put_picture(answer(31));
        assert_eq!(inbox.take_picture(), None);
        inbox.put_picture(answer(30));
        assert_eq!(inbox.take_picture().map(|picture| (picture.request_id, picture.attempt)), Some((30, 8)));
        // An older request that could not be made does not end the newer wait either.
        inbox.await_picture(9, Some(40));
        inbox.cancel_picture(8);
        inbox.await_picture(8, None);
        inbox.put_picture(answer(40));
        assert_eq!(inbox.take_picture().map(|picture| picture.attempt), Some(9));
    }
}
