use super::ExternalDragOutcome;
use iced::futures::channel::oneshot;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, ClassType, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSView,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL};
use std::cell::RefCell;
use std::path::PathBuf;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoughtDragSource"]
    struct SoughtDragSource;

    unsafe impl NSObjectProtocol for SoughtDragSource {}

    unsafe impl NSDraggingSource for SoughtDragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_session_operation_mask(
            &self,
            _session: &NSDraggingSession,
            _context: isize,
        ) -> NSDragOperation {
            NSDragOperation::Copy | NSDragOperation::Move
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn dragging_session_ended(
            &self,
            _session: &NSDraggingSession,
            _screen_point: NSPoint,
            operation: NSDragOperation,
        ) {
            PENDING_OUTCOME.with(|cell| {
                if let Some(tx) = cell.borrow_mut().take() {
                    let outcome = if operation.contains(NSDragOperation::Move) {
                        ExternalDragOutcome::Moved
                    } else if operation.contains(NSDragOperation::Copy) {
                        ExternalDragOutcome::Copied
                    } else {
                        ExternalDragOutcome::Cancelled
                    };
                    let _ = tx.send(outcome);
                }
            });
        }
    }
);

thread_local! {
    static PENDING_OUTCOME: RefCell<Option<oneshot::Sender<ExternalDragOutcome>>> =
        const { RefCell::new(None) };
}

/// Starts a non-blocking AppKit dragging session on the main thread.
/// `NSView::beginDraggingSessionWithItems_event_source` returns immediately; completion is
/// delivered asynchronously via `SoughtDragSource::dragging_session_ended`.
pub fn start_outbound_drag(
    ns_view_ptr: *mut std::ffi::c_void,
    paths: Vec<PathBuf>,
    _prefer_move: bool,
    outcome_tx: oneshot::Sender<ExternalDragOutcome>,
) {
    unsafe {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            let _ = outcome_tx.send(ExternalDragOutcome::Unsupported(
                "AppKit drag must start on the main thread".to_string(),
            ));
            return;
        };

        let app = NSApplication::sharedApplication(mtm);
        let Some(event) = app.currentEvent() else {
            let _ = outcome_tx.send(ExternalDragOutcome::Cancelled);
            return;
        };

        let view: &NSView = &*(ns_view_ptr as *const NSView);
        let mut items: Vec<Retained<NSDraggingItem>> = Vec::with_capacity(paths.len());
        let loc = event.locationInWindow();
        let frame = NSRect::new(loc, NSSize::new(32.0, 32.0));

        for path in &paths {
            let s = NSString::from_str(&path.to_string_lossy());
            let url = NSURL::fileURLWithPath(&s);
            let writer = ProtocolObject::from_retained(url);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), &writer);
            item.setDraggingFrame_contents(frame, None);
            items.push(item);
        }

        let ns_items = NSArray::from_retained_slice(&items);
        let source_obj: Retained<SoughtDragSource> = msg_send![SoughtDragSource::class(), new];
        let source_proto = ProtocolObject::from_ref(&*source_obj);

        PENDING_OUTCOME.with(|cell| {
            if let Some(prev) = cell.borrow_mut().replace(outcome_tx) {
                let _ = prev.send(ExternalDragOutcome::Cancelled);
            }
        });

        let _session = view.beginDraggingSessionWithItems_event_source(&ns_items, &event, source_proto);
    }
}
