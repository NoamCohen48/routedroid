use super::duration;

#[test]
fn what_people_type() {
    for (text, millis) in [
        ("0", 0),
        ("0s", 0),
        ("500ms", 500),
        ("90s", 90_000),
        ("1.5s", 1_500),
        ("5m", 300_000),
        ("1h30m", 5_400_000),
        ("1h 30m", 5_400_000),
        ("2 minutes", 120_000),
        ("1d", 86_400_000),
    ] {
        assert_eq!(duration(text).unwrap().as_millis(), millis, "{text}");
    }
}

#[test]
fn what_is_refused() {
    for text in ["", "5", "-5s", "soon"] {
        assert!(duration(text).is_err(), "{text:?}");
    }
}
