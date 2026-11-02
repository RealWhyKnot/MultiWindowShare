use multiwindowshare_core::process_tree::{CreationTime, ProcessEntry, ProcessId, ProcessTree};

const EXPLORER: ProcessId = ProcessId(10);
const SELF: ProcessId = ProcessId(20);
const BROWSER: ProcessId = ProcessId(30);
const BROWSER_AUDIO: ProcessId = ProcessId(31);
const GAME: ProcessId = ProcessId(40);

fn processes() -> [ProcessEntry; 5] {
    [
        entry(EXPLORER, ProcessId(4), 100),
        entry(SELF, EXPLORER, 200),
        entry(BROWSER, EXPLORER, 300),
        entry(BROWSER_AUDIO, BROWSER, 310),
        entry(GAME, ProcessId(999), 400),
    ]
}

fn entry(id: ProcessId, parent_id: ProcessId, created_at: u64) -> ProcessEntry {
    ProcessEntry {
        id,
        parent_id,
        created_at: CreationTime(created_at),
    }
}

#[test]
fn finds_an_ancestor_up_the_chain() {
    let tree = ProcessTree::new(&processes());
    assert!(tree.is_ancestor(EXPLORER, BROWSER_AUDIO));
    assert!(tree.is_ancestor(BROWSER, BROWSER_AUDIO));
    assert!(!tree.is_ancestor(BROWSER_AUDIO, BROWSER));
    assert!(!tree.is_ancestor(BROWSER, SELF));
}

#[test]
fn stops_at_a_parent_whose_id_was_reused() {
    let mut reused = processes();
    reused[0] = entry(EXPLORER, ProcessId(4), 250);
    let tree = ProcessTree::new(&reused);
    assert!(!tree.is_ancestor(EXPLORER, SELF));
    assert!(tree.is_ancestor(EXPLORER, BROWSER_AUDIO));
}

#[test]
fn trusts_a_link_when_a_creation_time_is_unknown() {
    let mut unknown = processes();
    unknown[1] = entry(SELF, EXPLORER, 0);
    assert!(ProcessTree::new(&unknown).is_ancestor(EXPLORER, SELF));
}

#[test]
fn survives_a_self_parented_entry() {
    assert!(
        !ProcessTree::new(&[entry(ProcessId(5), ProcessId(5), 1)])
            .is_ancestor(ProcessId(7), ProcessId(5))
    );
}

#[test]
fn refuses_sources_that_contain_this_process() {
    let plan = ProcessTree::new(&processes()).plan(&[EXPLORER, SELF, GAME], SELF);
    assert_eq!(plan.capture, [GAME]);
    assert_eq!(plan.contains_self, [EXPLORER, SELF]);
}

#[test]
fn captures_a_nested_source_only_through_its_ancestor() {
    let plan = ProcessTree::new(&processes()).plan(&[BROWSER_AUDIO, BROWSER, GAME, GAME], SELF);
    assert_eq!(plan.capture, [BROWSER, GAME]);
    assert_eq!(plan.contains_self.len(), 0);
}
