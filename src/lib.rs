//! Pure core library for `okfq`.

/// Returns the `okfq` package name.
#[must_use]
pub const fn package_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

#[cfg(test)]
mod tests {
    use super::package_name;

    #[test]
    fn package_name_is_okfq() {
        assert_eq!(package_name(), "okfq");
    }
}
