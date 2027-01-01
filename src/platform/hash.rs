//! SHA-256 của Windows (CNG), để kiểm tra file tải về.

use windows::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptHashData,
};

/// Băm dần từng khúc.
pub struct Sha256(BCRYPT_HASH_HANDLE);

impl Sha256 {
    /// `None` nếu Windows không cho tạo; khi đó không có gì được coi là đã kiểm tra.
    pub fn new() -> Option<Self> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        // SAFETY: `hash` là nơi nhận handle; dùng handle thuật toán dựng sẵn của Windows 10 trở lên.
        let status =
            unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0) };
        status.is_ok().then_some(Self(hash))
    }

    #[must_use]
    pub fn add(&mut self, data: &[u8]) -> bool {
        // SAFETY: handle còn sống tới khi `self` bị hủy.
        unsafe { BCryptHashData(self.0, data, 0) }.is_ok()
    }

    pub fn finish(self) -> Option<[u8; 32]> {
        let mut digest = [0; 32];
        // SAFETY: như trên; bộ đệm đúng 32 byte của SHA-256.
        let status = unsafe { BCryptFinishHash(self.0, &mut digest, 0) };
        status.is_ok().then_some(digest)
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: handle do BCryptCreateHash trả về và chỉ hủy một lần.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_digests() {
        for (parts, expected) in [
            (
                vec![],
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                vec!["a", "bc"],
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
        ] {
            let mut hash = Sha256::new().unwrap();
            assert!(parts.iter().all(|p| hash.add(p.as_bytes())));
            let hex: String = hash
                .finish()
                .unwrap()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(hex, expected);
        }
    }
}
