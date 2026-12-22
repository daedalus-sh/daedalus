//! The six digits a person compares when a device joins: the joining device
//! shows them, the page where the owner approves it shows them, and they are
//! equal only when both sides speak of the same box key and device key.
//!
//! The box draws `nonce` after it has the device's key. A device that chose
//! its key after seeing the nonce could search for one with a wanted code;
//! drawn after, a wrong device matches one time in a million per attempt,
//! and attempts are limited by address. Not a secret and not a credential:
//! it proves nothing by itself, the owner's approval names the full key.
use sha2::{Digest, Sha256};

/// `"123 456"`: always six digits, spaced for reading aloud.
pub fn pairing_code(controller: &[u8; 32], device: &[u8; 32], nonce: &[u8; 32]) -> String {
    let d = Sha256::new()
        .chain_update(b"daedalus-pairing-code-v1\0")
        .chain_update(controller)
        .chain_update(device)
        .chain_update(nonce)
        .finalize();
    let mut head = [0; 8];
    head.copy_from_slice(&d[..8]);
    let n = u64::from_be_bytes(head) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

#[cfg(test)]
mod tests {
    use super::pairing_code;

    #[test]
    fn six_digits_that_follow_every_input() {
        let (a, b, c) = ([1; 32], [2; 32], [3; 32]);
        let code = pairing_code(&a, &b, &c);
        assert_eq!(code.len(), 7);
        assert!(code.char_indices().all(|(i, ch)| if i == 3 {
            ch == ' '
        } else {
            ch.is_ascii_digit()
        }));
        assert_eq!(code, pairing_code(&a, &b, &c));
        for other in [
            pairing_code(&b, &a, &c),
            pairing_code(&a, &c, &b),
            pairing_code(&a, &b, &[4; 32]),
        ] {
            assert_ne!(code, other);
        }
    }
}
