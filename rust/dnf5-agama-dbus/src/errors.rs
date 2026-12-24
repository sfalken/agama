use std::{error::Error, fmt};

pub type Dnf5Result<A> = Result<A, Dnf5Error>;

#[derive(Debug)]
pub struct Dnf5Error {
    details: String,
    problems: Vec<Problem>,
}

/// What kind of problem the solver found, from libdnf5's `GoalProblem`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemKind {
    /// Nothing matches the spec (not found, or only in a source repository).
    NotFound,
    /// The spec matches only excluded packages.
    Excluded,
    /// Conflicting or unsatisfiable dependencies.
    Solver,
    /// Any other `GoalProblem` value (the raw bitmask).
    Other(u32),
}

impl ProblemKind {
    // GoalProblem bits (libdnf5/base/goal_elements.hpp)
    const SOLVER_ERROR: u32 = 1 << 0;
    const NOT_FOUND: u32 = 1 << 1;
    const EXCLUDED: u32 = 1 << 2;
    const ONLY_SRC: u32 = 1 << 3;
    const NOT_FOUND_IN_REPOSITORIES: u32 = 1 << 4;
    const SOLVER_PROBLEM_STRICT_RESOLVEMENT: u32 = 1 << 13;
    const EXCLUDED_VERSIONLOCK: u32 = 1 << 17;

    pub fn from_bits(bits: u32) -> Self {
        let any = |mask: u32| bits & mask != 0;
        if any(Self::SOLVER_ERROR | Self::SOLVER_PROBLEM_STRICT_RESOLVEMENT) {
            Self::Solver
        } else if any(Self::NOT_FOUND | Self::ONLY_SRC | Self::NOT_FOUND_IN_REPOSITORIES) {
            Self::NotFound
        } else if any(Self::EXCLUDED | Self::EXCLUDED_VERSIONLOCK) {
            Self::Excluded
        } else {
            Self::Other(bits)
        }
    }
}

/// A problem found while resolving the transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    /// libdnf5 `GoalAction` that raised it (e.g., 0 for install).
    pub action: u32,
    /// What was requested (usually a package spec).
    pub spec: Option<String>,
    /// Extra data given by libdnf5 (e.g., hints).
    pub details: Vec<String>,
    /// Human readable description, when libdnf5 gave one for this problem.
    pub message: Option<String>,
}

impl Dnf5Error {
    pub fn new(msg: &str) -> Dnf5Error {
        Dnf5Error {
            details: msg.to_string(),
            problems: vec![],
        }
    }

    /// An error with the structured problems behind the message.
    pub fn with_problems(msg: &str, problems: Vec<Problem>) -> Dnf5Error {
        Dnf5Error {
            details: msg.to_string(),
            problems,
        }
    }

    /// The problems that caused the error. It is empty for the errors that
    /// do not come from the dependency solver.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }
}

impl fmt::Display for Dnf5Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.details)
    }
}

impl Error for Dnf5Error {}

impl From<zbus::Error> for Dnf5Error {
    fn from(error: zbus::Error) -> Self {
        Dnf5Error::new(&error.to_string())
    }
}

impl From<std::io::Error> for Dnf5Error {
    fn from(error: std::io::Error) -> Self {
        Dnf5Error::new(&error.to_string())
    }
}
