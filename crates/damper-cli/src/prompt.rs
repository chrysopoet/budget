//! The question `clear` asks before it removes every permit: the user types `permits`.

use std::io::{self, BufRead, Write};

/// The word the user types to confirm that every permit is removed.
pub const CONFIRM_WORD: &str = "permits";

/// Asks on `output` for [`CONFIRM_WORD`] and reads one line from `input`. True only when the line is
/// that word; an empty or wrong answer, or the end of input, is false.
pub fn confirm_clear(input: &mut impl BufRead, output: &mut impl Write) -> io::Result<bool> {
    write!(
        output,
        "This removes every permit, whoever holds it. Type '{CONFIRM_WORD}' to confirm: "
    )?;
    output.flush()?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    Ok(line.trim() == CONFIRM_WORD)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(typed: &str) -> bool {
        let mut asked = Vec::new();
        let confirmed = confirm_clear(&mut typed.as_bytes(), &mut asked).unwrap();
        let asked = String::from_utf8(asked).unwrap();
        assert!(
            asked.contains("every permit") && asked.contains("'permits'"),
            "{asked}"
        );
        confirmed
    }

    #[test]
    fn only_the_word_confirms() {
        assert!(answer("permits\n"));
        assert!(answer("  permits  \n"));
        assert!(!answer("\n"));
        assert!(!answer(""));
        assert!(!answer("yes\n"));
        assert!(!answer("Permits\n"));
    }
}
