//! The layers: How much an action intrudes on the bus it looks at.
//!
//! Every command declares one layer, and a program holds only commands of
//! the layers it may enter. The confinement is by what a program contains
//! and not by a flag, so a watching program cannot start or change anything
//! by accident: The code is not in it.

/// One rung of the ladder, from reading files to hooks in the kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Layer {
    /// Files and `/proc` are read. Nothing on any bus is touched.
    Files = 0,
    /// The bus is asked about itself. Nothing is started.
    AskBus = 1,
    /// The tool becomes a monitor, which costs the bus a copy of each message.
    Listen = 2,
    /// A running service is called, with the flag that forbids starting one.
    AskService = 3,
    /// A call is made that may start a service.
    Wake = 4,
    /// State is changed, a recording is replayed, load is generated.
    Drive = 5,
    /// A relay or proxy stands between one program and the bus, which then
    /// sees the relay and not the program.
    Interpose = 6,
    /// Hooks below the bus, with privilege.
    Kernel = 7,
}

impl Layer {
    /// Every layer, lowest first.
    pub(crate) const ALL: [Self; 8] = [
        Self::Files,
        Self::AskBus,
        Self::Listen,
        Self::AskService,
        Self::Wake,
        Self::Drive,
        Self::Interpose,
        Self::Kernel,
    ];

    /// The name a person reads in help and in a capture.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::AskBus => "ask the bus",
            Self::Listen => "listen",
            Self::AskService => "ask a service",
            Self::Wake => "wake",
            Self::Drive => "drive",
            Self::Interpose => "interpose",
            Self::Kernel => "kernel",
        }
    }
}

/// A program of the toolkit, by what it may do to the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Program {
    /// Watches and reads.
    See,
    /// Drives, and records everything it does.
    Do,
    /// Reads stored captures. It needs no bus.
    Tell,
    /// The optional service that keeps a rolling record.
    Keep,
    /// The helper that becomes a monitor on the system bus.
    Monitor,
}

impl Program {
    /// The name of the binary.
    pub(crate) fn bin(self) -> &'static str {
        match self {
            Self::See => "dbussee",
            Self::Do => "dbusdo",
            Self::Tell => "dbustell",
            Self::Keep => "dbuskeep",
            Self::Monitor => "dbussee-monitor",
        }
    }

    /// The layers this program may hold commands of.
    ///
    /// `dbuskeep` holds [`Layer::Kernel`], the kernel-level part, since
    /// stage 11: `dbuskeep kernel` loads the hooks and nothing else does.
    pub(crate) fn layers(self) -> &'static [Layer] {
        match self {
            Self::See => &[
                Layer::Files,
                Layer::AskBus,
                Layer::Listen,
                Layer::AskService,
            ],
            Self::Do => &[Layer::Wake, Layer::Drive, Layer::Interpose],
            Self::Tell => &[],
            Self::Keep => &[Layer::AskBus, Layer::Listen, Layer::Kernel],
            Self::Monitor => &[Layer::Listen],
        }
    }

    /// Whether a command of `layer` may be part of this program.
    pub(crate) fn may_hold(self, layer: Layer) -> bool {
        self.layers().contains(&layer)
    }
}

#[cfg(test)]
mod tests {
    use super::{Layer, Program};

    #[test]
    fn the_watching_program_holds_nothing_that_starts_changes_or_interposes() {
        for layer in [Layer::Wake, Layer::Drive, Layer::Interpose, Layer::Kernel] {
            assert!(
                !Program::See.may_hold(layer),
                "dbussee may not hold {layer:?}"
            );
        }
    }

    #[test]
    fn the_analyzer_holds_no_layer_at_all() {
        for layer in Layer::ALL {
            assert!(
                !Program::Tell.may_hold(layer),
                "dbustell may not hold {layer:?}"
            );
        }
    }

    #[test]
    fn the_helper_only_listens() {
        assert_eq!(Program::Monitor.layers(), &[Layer::Listen]);
    }

    #[test]
    fn every_layer_belongs_to_a_program_and_the_kernel_only_to_the_service() {
        for layer in Layer::ALL {
            let held = [Program::See, Program::Do, Program::Keep, Program::Monitor]
                .iter()
                .any(|p| p.may_hold(layer));
            assert!(held, "{layer:?}");
        }
        for p in [Program::See, Program::Do, Program::Tell, Program::Monitor] {
            assert!(
                !p.may_hold(Layer::Kernel),
                "{} may not hold the kernel",
                p.bin()
            );
        }
    }

    #[test]
    fn layers_are_ordered_by_how_much_they_intrude_and_each_is_named_once() {
        let mut sorted = Layer::ALL;
        sorted.sort();
        assert_eq!(sorted, Layer::ALL);
        let mut labels: Vec<_> = Layer::ALL.iter().map(|l| l.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), Layer::ALL.len());
    }
}
