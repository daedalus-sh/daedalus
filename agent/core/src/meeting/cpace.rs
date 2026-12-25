//! CPace over ristretto255 with SHA-512, first and second speaker
//! (draft-irtf-cfrg-cpace-21): both sides put in the same short password and
//! get the same strong key, and each run lets the other side test one guess.
//! Why this one and why written here: SPEC.md. The tests are the draft's own
//! vectors (B.3).

use anyhow::{ensure, Context, Result};
use curve25519_dalek::{
    ristretto::{CompressedRistretto, RistrettoPoint},
    scalar::Scalar,
    traits::IsIdentity,
};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha512};
use zeroize::{Zeroize, Zeroizing};

use super::join;

const DSI: &[u8] = b"CPaceRistretto255";
/// SHA-512's block, which the password and its padding fill.
const BLOCK: usize = 128;

fn generator(password: &[u8], context: &[u8], session: &[u8]) -> RistrettoPoint {
    let mut head = Zeroizing::new(Vec::with_capacity(BLOCK * 2));
    join(&mut head, &[DSI, password]);
    let pad = [0; BLOCK];
    let pad = &pad[..(BLOCK - 1).saturating_sub(head.len())];
    join(&mut head, &[pad, context, session]);
    let mut hash: [u8; 64] = Sha512::digest(&*head).into();
    let point = RistrettoPoint::from_uniform_bytes(&hash);
    hash.zeroize();
    point
}

/// One side's half: its secret number, and what it says aloud.
pub struct Half {
    secret: Zeroizing<Scalar>,
    pub share: [u8; 32],
}

impl Half {
    pub fn new(password: &[u8], context: &[u8], session: &[u8]) -> Self {
        let mut wide = Zeroizing::new([0; 64]);
        OsRng.fill_bytes(&mut *wide);
        let secret = Scalar::from_bytes_mod_order_wide(&wide);
        Self::with(secret, password, context, session)
    }

    fn with(secret: Scalar, password: &[u8], context: &[u8], session: &[u8]) -> Self {
        let share = (generator(password, context, session) * secret).compress();
        Self {
            secret: Zeroizing::new(secret),
            share: share.to_bytes(),
        }
    }

    /// The key. `first` and `second` are what each speaker said: its share
    /// and the name of its part. A share that is no point, or the one that
    /// would make any password right, is refused.
    pub fn finish(
        self,
        theirs: &[u8; 32],
        session: &[u8],
        first: (&[u8; 32], &[u8]),
        second: (&[u8; 32], &[u8]),
    ) -> Result<Zeroizing<[u8; 64]>> {
        let point = CompressedRistretto(*theirs)
            .decompress()
            .context("not a share")?;
        let shared = point * *self.secret;
        ensure!(!shared.is_identity(), "not a share");
        let shared = Zeroizing::new(shared.compress().to_bytes());
        let mut all = Zeroizing::new(Vec::with_capacity(256));
        join(
            &mut all,
            &[
                b"CPaceRistretto255_ISK",
                session,
                &*shared,
                first.0,
                first.1,
            ],
        );
        join(&mut all, &[second.0, second.1]);
        Ok(Zeroizing::new(Sha512::digest(&*all).into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h<const N: usize>(text: &str) -> [u8; N] {
        hex::decode(text).unwrap().try_into().unwrap()
    }

    #[test]
    fn the_drafts_own_vectors() {
        let context = hex::decode("0b415f696e69746961746f720b425f726573706f6e646572").unwrap();
        let session: [u8; 16] = h("7e4b4791d6a8ef019b936c79fb7f2c57");
        assert_eq!(
            generator(b"Password", &context, &session).compress().0,
            h("222b6b195fe84b1652badb6f6a3ae3d24341e7306967f0b8115b40d5698c7e56")
        );
        let half = |secret| {
            Half::with(
                Scalar::from_bytes_mod_order(h(secret)),
                b"Password",
                &context,
                &session,
            )
        };
        let a = half("da3d23700a9e5699258aef94dc060dfda5ebb61f02a5ea77fad53f4ff0976d08");
        let b = half("d2316b454718c35362d83d69df6320f38578ed5984651435e2949762d900b80d");
        let ya = h("d6bac480f2c386c394efc7c47adb9925dcd2630b64f240c50f8d0eec482b9157");
        let yb = h("3ea7e0b19560d7c0b0f5734f63b955286dfa8232b5ebe63324e2d9e7433f7258");
        assert_eq!((a.share, b.share), (ya, yb));
        let key: [u8; 64] = h("b69effbf61b51d56401c0f65601abe428de8206feaaf0e32198896dcae7b35cd2b38950a39dfd5d4a79164614c2984f7daa460b588c1e80c3fa2068af7900447");
        let (first, second) = ((&ya, b"ADa".as_slice()), (&yb, b"ADb".as_slice()));
        assert_eq!(*a.finish(&yb, &session, first, second).unwrap(), key);
        assert_eq!(*b.finish(&ya, &session, first, second).unwrap(), key);
    }

    #[test]
    fn a_share_that_gives_the_key_away_is_refused() {
        // The neutral point, and bytes that are no point.
        for bad in [[0; 32], [0xff; 32], [1; 32]] {
            let half = Half::new(b"p", b"c", b"s");
            let mine = half.share;
            assert!(half
                .finish(&bad, b"s", (&mine, b"a"), (&bad, b"b"))
                .is_err());
        }
    }
}
