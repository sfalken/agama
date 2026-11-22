// Copyright (c) [2026] SUSE LLC
//
// All Rights Reserved.
//
// This program is free software; you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the Free
// Software Foundation; either version 2 of the License, or (at your option)
// any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT
// ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
// FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License for
// more details.
//
// You should have received a copy of the GNU General Public License along
// with this program; if not, contact SUSE LLC.
//
// To contact SUSE LLC about this file by physical or electronic mail, you may
// find current contact information at www.suse.com.

//! Selection of the package management backend.

use agama_utils::kernel_cmdline::KernelCmdline;
use std::{path::Path, str::FromStr};

/// File that sets the backend, written when the image is built.
const BACKEND_FILE: &str = "/etc/agama.d/software-backend";
/// Kernel command-line argument that sets the backend.
const BACKEND_ARG: &str = "inst.software_backend";

#[derive(thiserror::Error, Debug)]
#[error("Unknown software backend '{0}' (expected 'zypp' or 'dnf5')")]
pub struct UnknownBackend(String);

/// Library used to select and install the software.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoftwareBackend {
    #[default]
    Zypp,
    Dnf5,
}

impl FromStr for SoftwareBackend {
    type Err = UnknownBackend;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_lowercase().as_str() {
            "zypp" => Ok(Self::Zypp),
            "dnf5" => Ok(Self::Dnf5),
            other => Err(UnknownBackend(other.to_string())),
        }
    }
}

impl SoftwareBackend {
    /// Returns the backend to use.
    ///
    /// The kernel command-line takes precedence over the backend file. If none
    /// of them is set, it defaults to libzypp.
    pub fn detect(cmdline: &KernelCmdline) -> Result<Self, UnknownBackend> {
        Self::detect_with_file(cmdline, BACKEND_FILE)
    }

    fn detect_with_file<P: AsRef<Path>>(
        cmdline: &KernelCmdline,
        file: P,
    ) -> Result<Self, UnknownBackend> {
        if let Some(value) = cmdline.get_last(BACKEND_ARG) {
            return value.parse();
        }

        // A missing file just means that the default is used.
        match std::fs::read_to_string(file) {
            Ok(content) => content.parse(),
            Err(_) => Ok(Self::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SoftwareBackend;
    use agama_utils::kernel_cmdline::KernelCmdline;
    use std::path::PathBuf;
    use tempfile::TempDir;

    fn backend_file(dir: &TempDir, content: &str) -> PathBuf {
        let file = dir.path().join("software-backend");
        std::fs::write(&file, content).unwrap();
        file
    }

    #[test]
    fn test_default() {
        let dir = TempDir::new().unwrap();
        let cmdline = KernelCmdline::parse_str("rd.neednet");
        let backend =
            SoftwareBackend::detect_with_file(&cmdline, dir.path().join("missing")).unwrap();
        assert_eq!(backend, SoftwareBackend::Zypp);
    }

    #[test]
    fn test_from_file() {
        let dir = TempDir::new().unwrap();
        let file = backend_file(&dir, "dnf5\n");
        let backend = SoftwareBackend::detect_with_file(&KernelCmdline::default(), file).unwrap();
        assert_eq!(backend, SoftwareBackend::Dnf5);
    }

    #[test]
    fn test_from_cmdline() {
        let dir = TempDir::new().unwrap();
        let cmdline = KernelCmdline::parse_str("inst.software_backend=DNF5");
        let backend =
            SoftwareBackend::detect_with_file(&cmdline, dir.path().join("missing")).unwrap();
        assert_eq!(backend, SoftwareBackend::Dnf5);
    }

    #[test]
    fn test_cmdline_overrides_file() {
        let dir = TempDir::new().unwrap();
        let file = backend_file(&dir, "dnf5\n");
        let cmdline = KernelCmdline::parse_str("inst.software_backend=zypp");
        let backend = SoftwareBackend::detect_with_file(&cmdline, file).unwrap();
        assert_eq!(backend, SoftwareBackend::Zypp);
    }

    #[test]
    fn test_unknown_backend() {
        let cmdline = KernelCmdline::parse_str("inst.software_backend=apt");
        let error = SoftwareBackend::detect_with_file(&cmdline, "/missing").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Unknown software backend 'apt' (expected 'zypp' or 'dnf5')"
        );
    }
}
