use super::*;

#[test]
fn the_delegate_answers_the_center() {
    let delegate = Delegate::with(State {
        shared: Arc::new(Shared::new(cpui::Waker::new(|| {}))),
        in_front: Mutex::new(HashSet::new()),
    });
    let methods = [
        Delegate::sel_center_will_present_notification_ch_block(),
        Delegate::sel_center_did_receive_notification_response(),
    ];
    for method in methods {
        assert!(delegate.responds_to_sel(method), "{method:?}");
    }
}

#[test]
fn a_request_carries_the_key_exactly() {
    let key = "task\u{0}42\n";
    let request = request(key, &Notification::new("Title").body("Body"));
    assert_eq!(rust_string(&request.id()), key);
}

#[test]
fn strings_round_trip_through_foundation() {
    // Keys come back exactly, including after a NUL.
    for text in ["审批 needed 😀", "task\u{0}42", "\t\n\r", ""] {
        assert_eq!(rust_string(&ns::String::with_str(text)), text);
    }
}
