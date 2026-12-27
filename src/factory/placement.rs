//! The pure sandbox placement rule: where a factory step's sandbox goes,
//! given the `[factory.sandboxes]` counts, what the factory already holds,
//! and whether the memory budget allows another local sandbox. No sandbox is
//! created here; `place` only decides.

#[cfg(test)]
#[path = "placement_tests.rs"]
mod tests;

/// The counts from `[factory.sandboxes]`: how many local and cloud sandboxes
/// factory runs may hold at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SandboxLimits {
    pub local: usize,
    pub cloud: usize,
}

/// What the factory already holds, by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub local: usize,
    pub cloud: usize,
}

/// Where a step's sandbox goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Local,
    Cloud,
    Wait,
}

/// Local while a local slot is free and the memory budget fits it, else
/// cloud while a cloud slot is free, else wait.
pub fn place(limits: &SandboxLimits, held: &Held, local_fits: bool) -> Placement {
    if held.local < limits.local && local_fits {
        return Placement::Local;
    }
    if held.cloud < limits.cloud {
        return Placement::Cloud;
    }
    Placement::Wait
}

/// The executor's own placement: local or wait, never the cloud (M54
/// behaviour 10: "The executor never goes to the cloud in M54").
pub fn place_executor(limits: &SandboxLimits, held: &Held, local_fits: bool) -> Placement {
    if held.local < limits.local && local_fits {
        Placement::Local
    } else {
        Placement::Wait
    }
}
