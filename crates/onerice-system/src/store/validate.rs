pub fn package_name(name: &str) -> Result<&str, String> {
    let valid = !name.is_empty()
        && name.len() <= 255
        && !name.starts_with(['-', '.'])
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'-')
        });
    valid
        .then_some(name)
        .ok_or_else(|| "Invalid package name".to_owned())
}

pub fn application_id(id: &str) -> Result<&str, String> {
    let segment = |segment: &str| {
        !segment.is_empty()
            && !segment.starts_with('-')
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    };
    let valid = id.len() <= 255 && id.split('.').count() >= 3 && id.split('.').all(segment);
    valid
        .then_some(id)
        .ok_or_else(|| "Invalid application id".to_owned())
}

pub fn dependency(text: &str) -> Result<&str, String> {
    let valid = text.len() <= 255
        && text
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'@' | b'+'))
        && text.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'@' | b'.' | b'_' | b'+' | b'-' | b':' | b'<' | b'>' | b'=' | b'~'
                )
        });
    valid
        .then_some(text)
        .ok_or_else(|| "The package has an invalid dependency".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_paths_are_rejected() {
        for name in [
            "",
            "-Syu",
            "--overwrite=*",
            ".hidden",
            "extra/nano",
            "a b",
            "a;b",
            "ä",
        ] {
            assert!(package_name(name).is_err(), "{name}");
        }
        for name in ["gtk4", "libc++", "yay-bin", "lib32-mesa", "r_x@1.2"] {
            assert!(package_name(name).is_ok(), "{name}");
        }
        for id in [
            "",
            "org.example",
            "--user.a.b",
            "org..example.App",
            "org.a/b.c",
            "org.a.-b",
        ] {
            assert!(application_id(id).is_err(), "{id}");
        }
        assert!(application_id("org.example.App-2_x").is_ok());
        for text in ["", "-S", "foo bar", "/etc/passwd", "$(id)"] {
            assert!(dependency(text).is_err(), "{text}");
        }
        for text in ["glibc>=2.38", "libfoo.so=1-64", "python<3.15"] {
            assert!(dependency(text).is_ok(), "{text}");
        }
    }
}
