/// An ability this system has no implementation of, as the end of "this
/// system cannot …". What needs it is refused: a check that does not exist
/// here never passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsupported(pub &'static str);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "this system cannot {}", self.0)
    }
}
impl std::error::Error for Unsupported {}

impl From<Unsupported> for std::io::Error {
    fn from(e: Unsupported) -> Self {
        Self::new(std::io::ErrorKind::Unsupported, e)
    }
}
