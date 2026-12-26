use super::*;

#[test]
fn concurrent_responses_keep_the_longer_delay_and_allow_exact_expiry() {
    let ms = Duration::from_millis;
    let mut limit = Cooldown::default();
    let seconds = |header| RateLimited::from_header(Some(header), SystemTime::UNIX_EPOCH);
    assert!(limit.remaining(ms(0)).is_none());
    limit.record(ms(100), seconds("10"));
    limit.record(ms(1100), seconds("1"));
    assert_eq!(limit.remaining(ms(0)).unwrap().retry_in_seconds, 10);
    assert_eq!(limit.remaining(ms(1100)).unwrap().retry_in_seconds, 9);
    limit.record(ms(1800), seconds("20"));
    let active = limit.remaining(ms(21799)).unwrap();
    assert_eq!(active.retry_in_seconds, 1);
    assert_eq!(active.retry_after_seconds, Some(20));
    assert!(limit.remaining(ms(21800)).is_none());
    assert!(limit.remaining(ms(0)).is_none());
    limit.record(ms(0), seconds("0"));
    assert!(limit.remaining(ms(0)).is_none());
}

#[test]
fn http_date_is_rounded_up_and_invalid_headers_are_bounded_by_the_default() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_millis(1);
    assert_eq!(
        RateLimited::from_header(Some("Thu, 01 Jan 1970 00:00:23 GMT"), now).retry_in_seconds,
        23
    );
    for input in [None, Some("1.5"), Some("bad date")] {
        assert_eq!(RateLimited::from_header(input, now).retry_in_seconds, 60);
    }
}
