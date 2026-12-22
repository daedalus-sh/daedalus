//! A system where this program cannot yet tell its own SSH terminal from a
//! redirection: none is ever opened, so nothing is asked and nothing issued.
use anyhow::Result;
use daedalus_controller_core::Unsupported;
use std::{convert::Infallible, fs::File};
use zeroize::Zeroizing;

pub(super) struct Terminal {
    pub file: File,
    never: Infallible,
}

impl Terminal {
    pub fn open() -> Result<Self> {
        Err(Unsupported("check an SSH terminal").into())
    }
    pub fn line(&mut self, _: &str, _: usize) -> Result<Zeroizing<String>> {
        match self.never {}
    }
    pub fn confirm(&mut self) -> Result<bool> {
        match self.never {}
    }
    pub fn confirm_action(&mut self, _: &'static str) -> Result<bool> {
        match self.never {}
    }
    pub fn password(&mut self, _: usize) -> Result<Zeroizing<String>> {
        match self.never {}
    }
}
