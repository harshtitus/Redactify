//! TRD 53: original values are wiped from memory when their owner is dropped.
//!
//! The allocator below looks at each marked buffer as it is freed, which is the
//! only sound place to see whether it was wiped first.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, Ordering};

use redactify_lib::models::DocumentLocation;
use redactify_lib::placeholder::{PlaceholderEntity, PlaceholderOccurrence};

const VALUE: &[u8] = b"wipe-probe-entity-value";
const TEXT: &[u8] = b"wipe-probe-occurrence-text";

static VALUE_LEFT: AtomicBool = AtomicBool::new(false);
static TEXT_LEFT: AtomicBool = AtomicBool::new(false);

struct Probe;

// SAFETY: every call is passed straight to the system allocator. A buffer is
// read only when its size is exactly a marker's, before it is freed.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        System.alloc_zeroed(layout)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        for (marker, left) in [(VALUE, &VALUE_LEFT), (TEXT, &TEXT_LEFT)] {
            if layout.size() == marker.len()
                && std::slice::from_raw_parts(pointer, layout.size()) == marker
            {
                left.store(true, Ordering::SeqCst);
            }
        }
        System.dealloc(pointer, layout);
    }
}

#[global_allocator]
static PROBE: Probe = Probe;

fn owned(marker: &[u8]) -> String {
    String::from_utf8(marker.to_vec()).expect("ASCII marker")
}

#[test]
fn a_dropped_entity_leaves_no_original_value_behind() {
    // The probe itself works: an ordinary string is freed unwiped.
    drop(std::hint::black_box(owned(TEXT)));
    assert!(
        TEXT_LEFT.swap(false, Ordering::SeqCst),
        "the probe saw nothing"
    );

    drop(std::hint::black_box(PlaceholderEntity {
        entity_id: "entity-001".to_string(),
        placeholder: "[RDT-PERSON-0001]".to_string(),
        category: "PERSON".to_string(),
        original_value: owned(VALUE),
        occurrences: vec![PlaceholderOccurrence {
            occurrence_id: "occurrence-001".to_string(),
            location: DocumentLocation::TextOffset { start: 0, end: 1 },
            segment_id: "segment".to_string(),
            original_context_hash: None,
            original_text: Some(owned(TEXT)),
        }],
    }));

    assert!(
        !VALUE_LEFT.load(Ordering::SeqCst),
        "original_value was freed without being wiped"
    );
    assert!(
        !TEXT_LEFT.load(Ordering::SeqCst),
        "occurrence original_text was freed without being wiped"
    );
}
