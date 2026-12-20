use std::fmt;

use ring::digest;

pub(crate) struct Tokens {
    seed: [u8; 32],
    counter: u64,
}

impl Tokens {
    pub(crate) fn new(seed: [u8; 32]) -> Self {
        Self { seed, counter: 0 }
    }

    pub(crate) fn token(&mut self) -> [u8; 32] {
        let mut context = digest::Context::new(&digest::SHA256);
        context.update(&self.seed);
        context.update(&self.counter.to_be_bytes());
        self.counter += 1;
        let mut token = [0; 32];
        token.copy_from_slice(context.finish().as_ref());
        token
    }

    pub(crate) fn session_id(&mut self) -> [u8; 16] {
        let mut id = [0; 16];
        id.copy_from_slice(&self.token()[..16]);
        id
    }
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("issued", &self.counter)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_differs_and_the_sequence_repeats_for_the_same_seed() {
        let mut first = Tokens::new([7; 32]);
        let mut second = Tokens::new([7; 32]);
        let a = first.token();
        let b = first.token();
        assert_ne!(a, b);
        assert_eq!(second.token(), a);
        assert_ne!(Tokens::new([8; 32]).token(), a);
    }

    #[test]
    fn the_seed_never_shows_in_debug_output() {
        let printed = format!("{:?}", Tokens::new([0xab; 32]));
        assert!(!printed.contains("171"), "{printed}");
    }
}
