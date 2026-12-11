//! Bytes from the operating system's CSPRNG, with `std` only (no new dependency): `/dev/urandom` on Unix and
//! `ProcessPrng` (the call `std` seeds its own hash maps with) on Windows.

use std::io;

/// A random identifier with the URL-safe alphabet used for page IDs (ID-2).
pub fn id(len: usize) -> io::Result<String> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = vec![0; len];
    fill(&mut bytes)?;
    Ok(bytes
        .into_iter()
        .map(|b| ALPHABET[(b & 63) as usize] as char)
        .collect())
}

/// Fills `buffer` with random bytes from the operating system.
#[cfg(unix)]
pub fn fill(buffer: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(buffer)
}

/// Fills `buffer` with random bytes from the operating system.
#[cfg(windows)]
pub fn fill(buffer: &mut [u8]) -> io::Result<()> {
    #[link(name = "bcryptprimitives", kind = "raw-dylib")]
    unsafe extern "system" {
        fn ProcessPrng(data: *mut u8, len: usize) -> i32;
    }
    // SAFETY: `buffer` is valid for writes of `buffer.len()` bytes, and `ProcessPrng` writes at most that many.
    if unsafe { ProcessPrng(buffer.as_mut_ptr(), buffer.len()) } == 0 {
        return Err(io::Error::other("ProcessPrng failed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn fills_with_distinct_bytes() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        fill(&mut a).unwrap();
        fill(&mut b).unwrap();
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }
}
