//! Accented capitals as a plain letter and a mark, for the pixel fonts that
//! have none of their own (the fight's 3x5 letters) or squash the letter to
//! make room for it (Press Start 2P, see [`crate::fontgen`]).

/// Each mark (its spacing form), the letters wearing it and their bases.
const MARKS: [(char, &str, &str); 11] = [
    ('´', "ÁÉÍÓÚÝĆŃŚŹ", "AEIOUYCNSZ"),
    ('`', "ÀÈÌÒÙ", "AEIOU"),
    ('^', "ÂÊÎÔÛ", "AEIOU"),
    ('~', "ÃÕÑ", "AON"),
    ('¨', "ÄËÏÖÜŸ", "AEIOUY"),
    ('ˇ', "ŠŽČĎĚŇŘŤ", "SZCDENRT"),
    ('˘', "ĞĂ", "GA"),
    ('˙', "İŻ", "IZ"),
    ('˝', "ŐŰ", "OU"),
    ('¸', "ÇŞȘȚ", "CSST"),
    ('˛', "ĄĘ", "AE"),
];

/// The plain letter and the mark of an accented capital.
pub fn split(c: char) -> Option<(char, char)> {
    MARKS.iter().find_map(|&(mark, with, base)| {
        let k = with.chars().position(|w| w == c)?;
        Some((base.chars().nth(k)?, mark))
    })
}

/// A mark that sits above the letter as two rows of pixels (`X`), or `None`
/// for those that hang below it.
pub fn above(mark: char) -> Option<[&'static str; 2]> {
    Some(match mark {
        '´' => ["..XX", ".XX."],
        '`' => ["XX..", ".XX."],
        '^' => [".XX.", "X..X"],
        '~' => [".XX.X", "X.XX."],
        '¨' => [".....", "XX.XX"],
        'ˇ' | '˘' => ["X..X", ".XX."],
        '˙' => ["..", "XX"],
        '˝' => [".XX.XX", "XX.XX."],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_has_its_base() {
        for (mark, with, base) in MARKS {
            assert_eq!(with.chars().count(), base.chars().count(), "{mark}");
        }
        assert_eq!(split('Ã'), Some(('A', '~')));
        assert_eq!(split('Ç'), Some(('C', '¸')));
        assert_eq!(split('A'), None);
    }
}
