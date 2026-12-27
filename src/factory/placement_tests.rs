// Included by `placement.rs` behind `#[cfg(test)]`, so this file is test code
// even though it has no `#[cfg(test)]` of its own.
use super::{Held, Placement, SandboxLimits, place, place_executor};

fn limits(local: usize, cloud: usize) -> SandboxLimits {
    SandboxLimits { local, cloud }
}

#[test]
fn placement_follows_the_limits() {
    let local_two = limits(2, 0);
    assert_eq!(
        place(&local_two, &Held::default(), true),
        Placement::Local,
        "a free local slot with memory room is local"
    );
    assert_eq!(
        place(&local_two, &Held { local: 2, cloud: 0 }, true),
        Placement::Wait,
        "both local slots held is a wait"
    );

    let cloud_only = limits(0, 3);
    assert_eq!(
        place(&cloud_only, &Held::default(), true),
        Placement::Cloud,
        "zero local with cloud room is cloud"
    );

    let both = limits(1, 1);
    assert_eq!(
        place(&both, &Held::default(), false),
        Placement::Cloud,
        "no memory room but cloud room is cloud"
    );
    assert_eq!(
        place(&both, &Held { local: 1, cloud: 1 }, false),
        Placement::Wait,
        "no memory room and no cloud room is a wait"
    );

    let cloud_free = limits(2, 1);
    assert_eq!(
        place_executor(&cloud_free, &Held::default(), false),
        Placement::Wait,
        "the executor waits rather than going to the cloud"
    );
    assert_eq!(
        place_executor(&cloud_free, &Held::default(), true),
        Placement::Local,
        "the executor takes a local slot that fits"
    );
    assert_eq!(
        place_executor(&cloud_free, &Held { local: 2, cloud: 0 }, true),
        Placement::Wait,
        "the executor waits when local is full, cloud or not"
    );
}
