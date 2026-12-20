use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use std::path::PathBuf;

fn packages() -> Vec<WorkspacePackage> {
    (0..32)
        .map(|i| WorkspacePackage {
            name: format!("@scope/pkg-{i:02}"),
            path: PathBuf::from(format!("packages/pkg-{i:02}")),
            main_entry: None,
            source_entry: None,
        })
        .collect()
}

fn bytes(topology: &WorkspaceTopology) -> Vec<u8> {
    postcard::to_allocvec(topology).expect("serialize")
}

#[test]
fn the_topology_bytes_are_equal_for_two_topologies_of_the_same_packages() {
    let first = WorkspaceTopology::new(PathBuf::from("/repo"), packages());
    let second = WorkspaceTopology::new(PathBuf::from("/repo"), packages());

    assert!(
        bytes(&first) == bytes(&second),
        "the topology bytes differ between two builds"
    );
}

#[test]
fn the_topology_bytes_round_trip_and_keep_the_name_lookup() {
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), packages());

    let restored: WorkspaceTopology = postcard::from_bytes(&bytes(&topology)).expect("restore");

    assert_eq!(restored, topology);
    assert_eq!(
        restored
            .find_by_name("@scope/pkg-07")
            .map(|p| p.path.clone()),
        Some(PathBuf::from("packages/pkg-07"))
    );
}
