//! ACE number and item name formatting shared by death and NPC messages.
pub(super) fn source_number(value: u32) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index != 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(super) fn source_plural(name: &str) -> String {
    // ACE.Common.Extensions.StringExtensions.Pluralize at the pinned source.
    if name.ends_with("us") {
        format!("{name}s")
    } else if ["ch", "s", "sh", "x", "z"]
        .into_iter()
        .any(|ending| name.ends_with(ending))
    {
        format!("{name}es")
    } else if name.ends_with("th") {
        name.to_owned()
    } else {
        format!("{name}s")
    }
}
