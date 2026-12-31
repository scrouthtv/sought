/// Provider-specific identity and revision used to recheck a copied move source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveSourceStamp {
    pub identity: Vec<u64>,
    pub revision: Vec<u64>,
    pub directory: bool,
}
