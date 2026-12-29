pub mod format;
pub mod scripting;

/// Decode response bytes without copying valid UTF-8. Invalid UTF-8 uses the
/// same replacement rules as `String::from_utf8_lossy`.
pub fn response_bytes_to_string(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(body) => body,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    }
}

#[cfg(test)]
mod response_decode_tests {
    use super::response_bytes_to_string;

    #[test]
    fn valid_utf8_reuses_the_original_allocation() {
        let bytes = Vec::from("hello, 世界".as_bytes());
        let pointer = bytes.as_ptr();
        let body = response_bytes_to_string(bytes);
        assert_eq!(body, "hello, 世界");
        assert_eq!(body.as_ptr(), pointer);
    }

    #[test]
    fn invalid_utf8_preserves_lossy_replacement_behavior() {
        let bytes = vec![b'a', 0xf0, 0x90, 0x80, b'b', 0xff, 0xff, 0xc3];
        assert_eq!(
            response_bytes_to_string(bytes),
            "a\u{fffd}b\u{fffd}\u{fffd}\u{fffd}"
        );
    }
}
