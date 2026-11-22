use std::{error::Error, fmt};

pub type Dnf5Result<A> = Result<A, Dnf5Error>;

#[derive(Debug)]
pub struct Dnf5Error {
    details: String,
}

impl Dnf5Error {
    pub fn new(msg: &str) -> Dnf5Error {
        Dnf5Error {
            details: msg.to_string(),
        }
    }
}

impl fmt::Display for Dnf5Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.details)
    }
}

impl Error for Dnf5Error {}
