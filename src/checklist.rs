// SPDX-License-Identifier: GPL-3.0-only

//! The note's to-do lines, "- [ ] milk" and "- [x] bread", ticked off with
//! a click.

/// A to-do line's state and what's to do; None for other lines.
fn item(line: &str) -> Option<(bool, &str)> {
    let rest = line.trim_start().strip_prefix("- [")?;
    let done = match rest.chars().next()? {
        ' ' => false,
        'x' | 'X' => true,
        _ => return None,
    };
    let rest = rest[1..].strip_prefix(']')?;
    // "- [ ]milk" is no to-do; "- [ ]" alone is an empty one.
    (rest.trim_end().is_empty() || rest.starts_with(' ')).then(|| (done, rest.trim()))
}

/// The note's to-dos: (line number, done, what's to do).
pub fn items(text: &str) -> Vec<(usize, bool, &str)> {
    text.split('\n').enumerate().filter_map(|(i, line)| item(line).map(|(done, what)| (i, done, what))).collect()
}

/// The note with that line's to-do ticked, or unticked. The box's mark is
/// one character either way: the cursor stays where it was.
pub fn toggle(text: &str, line: usize) -> Option<String> {
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    let target = lines.get_mut(line)?;
    let (done, _) = item(target)?;
    let at = target.find("- [")? + 3;
    target.replace_range(at..at + 1, if done { " " } else { "x" });
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::{items, toggle};

    #[test]
    fn ticking() {
        let note = "Shopping\n- [ ] milk\n  - [x] bread\n- [ ]\n- [ ]eggs\n-[ ] tea";
        assert_eq!(items(note), vec![(1, false, "milk"), (2, true, "bread"), (3, false, "")]);
        assert_eq!(toggle(note, 1).unwrap(), "Shopping\n- [x] milk\n  - [x] bread\n- [ ]\n- [ ]eggs\n-[ ] tea");
        assert_eq!(toggle(note, 2).unwrap(), "Shopping\n- [ ] milk\n  - [ ] bread\n- [ ]\n- [ ]eggs\n-[ ] tea");
        assert_eq!(toggle("- [X] done\r\nnext", 0).unwrap(), "- [ ] done\r\nnext");
        // Not a to-do line, or past the end.
        assert_eq!(toggle(note, 0), None);
        assert_eq!(toggle(note, 4), None);
        assert_eq!(toggle(note, 9), None);
    }
}
