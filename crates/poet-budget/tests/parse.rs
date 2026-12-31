//! The core's parsers, on generated input: any text gives a value or a refusal with its error,
//! never a panic, and a value reads back from what it writes.

use poet_budget::{Amount, Class, Consumer, Error, PermitId};
use proptest::prelude::*;

proptest! {
    /// Any text is an amount or a refusal, never a panic.
    #[test]
    fn any_text_is_an_amount_or_a_refusal(text in "\\PC{0,40}") {
        let _ = Amount::parse(&text);
    }

    /// Text close to an amount reaches the number and unit checks, and never panics.
    #[test]
    fn text_close_to_an_amount_is_an_amount_or_a_refusal(
        number in "[0-9 ]{0,24}",
        unit in "(%|B|KiB|MiB|GiB|TiB|kB|GB|)",
    ) {
        let _ = Amount::parse(&format!("{number}{unit}"));
    }

    /// An amount reads back from what it writes.
    #[test]
    fn an_amount_reads_back_from_what_it_writes(bytes in any::<u64>(), percent in 0u8..=100) {
        for amount in [Amount::Bytes(bytes), Amount::Percent(percent)] {
            prop_assert_eq!(Amount::parse(&amount.to_string()), Ok(amount));
        }
    }

    /// A percentage above 100 is refused.
    #[test]
    fn a_percentage_above_100_is_refused(percent in 101u64..1_000_000) {
        let text = format!("{percent}%");
        prop_assert!(Amount::parse(&text).is_err());
    }

    /// Any text is a consumer, which is exactly that text, or an invalid request.
    #[test]
    fn any_text_is_a_consumer_or_an_invalid_request(text in "\\PC{0,80}") {
        match Consumer::parse(&text) {
            Ok(consumer) => prop_assert_eq!(consumer.as_str(), text.as_str()),
            Err(error) => prop_assert!(matches!(error, Error::InvalidRequest(_)), "{error:?}"),
        }
    }

    /// Every name of the stated form is a consumer.
    #[test]
    fn every_name_of_the_stated_form_is_a_consumer(name in "[A-Za-z0-9][A-Za-z0-9._-]{0,63}") {
        let consumer = Consumer::parse(&name).unwrap();
        prop_assert_eq!(consumer.as_str(), name.as_str());
    }

    /// A name longer than 64 is refused.
    #[test]
    fn a_name_longer_than_64_is_refused(name in "[a-z]{65,100}") {
        prop_assert!(matches!(Consumer::parse(&name), Err(Error::InvalidRequest(_))));
    }

    /// A permit id holds only lowercase letters and digits, 1 to 32 of them, so it is safe in a
    /// file name; anything else is no such permit.
    #[test]
    fn a_permit_id_is_safe_in_a_file_name(text in "\\PC{0,40}") {
        match PermitId::parse(&text) {
            Ok(id) => {
                prop_assert!(!id.as_str().is_empty() && id.as_str().len() <= 32);
                prop_assert!(id
                    .as_str()
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
            }
            Err(error) => prop_assert!(matches!(error, Error::NoSuchPermit(_)), "{error:?}"),
        }
    }

    /// Only `real` and `speculative` are classes.
    #[test]
    fn any_text_is_a_class_or_an_invalid_request(text in "\\PC{0,16}") {
        match Class::parse(&text) {
            Ok(class) => prop_assert_eq!(class.as_str(), text.as_str()),
            Err(error) => {
                prop_assert!(text != "real" && text != "speculative");
                prop_assert!(matches!(error, Error::InvalidRequest(_)), "{error:?}");
            }
        }
    }
}
