//! The `service` module of a build without the `emulator` feature: sessions
//! cannot start, so a `Service` value cannot exist.
use crate::{
    launch::Launch,
    model::{Geometry, Palette, SessionId, Update},
    Error,
};
use std::convert::Infallible;
use strop_core::{frontend_input::Input, theme::ThemeId};

pub use crate::transport::Target;

pub struct Service(Infallible);

impl Service {
    pub fn start(
        _session: SessionId,
        _target: Target,
        _launch: Launch,
        _geometry: Geometry,
        _keyboard: u8,
        _palette: Option<Palette>,
        _notify: impl Fn(SessionId) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        Err(Error::Unavailable("built without terminal support".into()))
    }
    pub fn input(&self, _value: Input) -> Result<(), Error> {
        match self.0 {}
    }
    pub fn resize(&self, _geometry: Geometry) -> Result<(), Error> {
        match self.0 {}
    }
    pub fn focus(&self, _focused: bool) -> Result<(), Error> {
        match self.0 {}
    }
    pub fn set_theme(&self, _theme: ThemeId) -> Result<(), Error> {
        match self.0 {}
    }
    pub fn stop(&mut self) {
        match self.0 {}
    }
    pub fn pending(&self) -> bool {
        match self.0 {}
    }
    pub fn take_update(&self) -> Option<Update> {
        match self.0 {}
    }
}
