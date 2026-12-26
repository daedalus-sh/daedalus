//! Apps in containers on Windows, where the agent does not run them: there is no
//! loop and no switch (`SUPPORTED`), and every call refuses.

use std::collections::BTreeSet;
use std::time::Duration;

use daedalus_plan::places::Places;

use crate::net::Sock;
use crate::node::containers::{Look, Machine, Ready, State};
use crate::util::Shutdown;

pub const SUPPORTED: bool = false;
pub const SHOWN: bool = false;

pub fn notes() -> Vec<String> {
    Vec::new()
}

const WHY: &str = "this agent runs apps on Linux and on a Mac";

pub fn connect(_: &str) -> std::io::Result<Sock> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub struct Door;

impl Door {
    pub fn open(_: &str, _: u16) -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    pub fn next(&self, _: Duration) -> std::io::Result<Option<Sock>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

pub struct Podman;

impl Podman {
    pub fn new(_: Shutdown) -> Self {
        Self
    }
    pub fn setup(&mut self) -> Result<(), String> {
        Err(WHY.into())
    }
    pub fn resting(&mut self) -> Result<bool, String> {
        Err(WHY.into())
    }
    pub fn restarted(&self) -> bool {
        false
    }
    pub fn leave(&mut self) {}
    pub fn remove(&mut self) -> Result<(), String> {
        Ok(())
    }
    pub fn answers(&mut self) -> bool {
        false
    }
    pub fn depart(&mut self, _: bool) -> Result<(), String> {
        Ok(())
    }
    pub fn rest(&mut self) -> Result<(), String> {
        Ok(())
    }
}

impl Machine for Podman {
    fn ready(&mut self) -> Result<Ready, String> {
        Err(WHY.into())
    }
    fn podman(&mut self, _: &[String], _: Option<&str>, _: Duration) -> Result<String, String> {
        Err(WHY.into())
    }
    fn root(&self) -> String {
        String::new()
    }
    fn places(&mut self) -> Result<Places, String> {
        Err(WHY.into())
    }
    fn save_places(&mut self, _: &Places) -> Result<(), String> {
        Err(WHY.into())
    }
    fn disk(&mut self, _: &str) -> Option<String> {
        None
    }
    fn files(&self) -> String {
        String::new()
    }
    fn private(&self) -> String {
        String::new()
    }
    fn look(&mut self, _: &str) -> Look {
        Look::Nothing
    }
    fn host_id(&mut self, _: u32) -> Result<u32, String> {
        Err(WHY.into())
    }
    fn wrote(&mut self, _: &str) -> Result<String, String> {
        Err(WHY.into())
    }
    fn write_file(&mut self, _: &str, _: &str) -> Result<(), String> {
        Err(WHY.into())
    }
    fn keep_files(&mut self, _: &BTreeSet<String>) {}
    fn save(&mut self, _: &State) -> Result<(), String> {
        Err(WHY.into())
    }
    fn written(&mut self) -> Result<(), String> {
        Err(WHY.into())
    }
    fn secret(&mut self, _: &str, _: &str) -> Result<Option<String>, String> {
        Err(WHY.into())
    }
    fn mint(&mut self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err(WHY.into())
    }
    fn made(&mut self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn note_made(&mut self, _: &str, _: &str) -> Result<(), String> {
        Err(WHY.into())
    }
    fn secret_path(&self, _: &str, _: &str) -> String {
        String::new()
    }
    fn with_secrets(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn forget_secrets(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn answers(&mut self, _: &str, _: &str) -> bool {
        false
    }
    fn sleep(&mut self, _: Duration) {}
    fn stopping(&self) -> bool {
        true
    }
}
