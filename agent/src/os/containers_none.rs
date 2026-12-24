//! Apps in containers on an OS the agent does not run them on: there is no
//! loop and no switch (`SUPPORTED`), and every call refuses.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::node::containers::{Look, Machine, Ready, State};
use crate::util::Shutdown;

pub const SUPPORTED: bool = false;

const WHY: &str = "this agent runs apps on Linux only";

pub struct Podman;

impl Podman {
    pub fn new(_: Shutdown) -> Self {
        Self
    }
    pub fn setup(&mut self) -> Result<(), String> {
        Err(WHY.into())
    }
    pub fn leave(&mut self) {}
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
    fn data(&self) -> String {
        String::new()
    }
    fn files(&self) -> String {
        String::new()
    }
    fn look(&mut self, _: &str) -> Look {
        Look::Nothing
    }
    fn host_id(&self, _: u32) -> Result<u32, String> {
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
    fn secret(&mut self, _: &str, _: &str) -> Result<Option<String>, String> {
        Err(WHY.into())
    }
    fn mint(&mut self, _: &str, _: &str, _: &str) -> Result<(), String> {
        Err(WHY.into())
    }
    fn port_free(&mut self, _: u16) -> bool {
        false
    }
    fn answers(&mut self, _: &str, _: &str) -> bool {
        false
    }
    fn sleep(&mut self, _: Duration) {}
    fn stopping(&self) -> bool {
        true
    }
}
