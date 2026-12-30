//! Templates as they're saved: named, and cleaned like signatures.

use crate::signature;
use crate::{Error, Result};

/// A template that can be saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clean {
    pub name: String,
    /// With its placeholders.
    pub html: String,
    pub text: String,
}

/// The template `name` with `html` as it's kept. An error says what's missing.
pub fn clean(name: &str, html: &str) -> Result<Clean> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Config("Give the template a name.".into()));
    }
    let html = signature::sanitize_template(html);
    let text = signature::body_text(&html);
    if text.is_empty() && !html.contains("<img") {
        return Err(Error::Config("Write the template first.".into()));
    }
    Ok(Clean {
        name: name.to_owned(),
        html,
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_need_a_name_and_something_in_them() {
        let refused = |name, html| clean(name, html).unwrap_err().to_string();
        assert_eq!(refused(" ", "<div>Hi</div>"), "Give the template a name.");
        assert_eq!(
            refused("Thanks", "<div><br></div><script>x</script>"),
            "Write the template first."
        );
        let kept = clean(
            " Thanks ",
            r#"<div onclick="x()">Hi <span data-placeholder="recipientFirstName" data-label="Recipient's first name">Recipient's first name</span></div>"#,
        )
        .unwrap();
        assert_eq!(kept.name, "Thanks");
        assert_eq!(
            kept.html,
            r#"<div>Hi <span data-placeholder="recipientFirstName" data-label="Recipient's first name">Recipient's first name</span></div>"#
        );
        assert_eq!(kept.text, "Hi Recipient's first name");
    }
}
