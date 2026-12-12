//! Add-Friend username validation (Rediscord brief §4.11, ported).
//! Pure functions only — the caller pairs with the live friends list.

/// Normalise a typed username: trim, strip leading '@', lowercase.
pub fn normalize_username(input: &str) -> String {
    input
        .trim()
        .trim_start_matches('@')
        .trim()
        .to_lowercase()
}

fn is_valid_username(normalized: &str) -> bool {
    (2..=32).contains(&normalized.len())
        && normalized
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Validate a friend request target.
/// `friends` is (normalised username, status) pairs.
/// Ok(normalised username) or Err(user-facing message).
pub fn validate_friend_request(
    input: &str,
    self_username: &str,
    friends: &[(String, String)],
) -> Result<String, String> {
    let normalized = normalize_username(input);
    if !is_valid_username(&normalized) {
        return Err(
            "Usernames are 2-32 characters: letters, numbers, underscores and periods."
                .to_string(),
        );
    }
    if normalized == normalize_username(self_username) {
        return Err("You can't send a friend request to yourself.".to_string());
    }
    if let Some((_, status)) = friends.iter().find(|(name, _)| name == &normalized) {
        match status.as_str() {
            "accepted" => {
                return Err("You're already friends with that user!".to_string());
            }
            "pending_incoming" => {
                return Err(
                    "That user already sent you a request. Check the Pending tab."
                        .to_string(),
                );
            }
            "pending_outgoing" => {
                return Err(format!(
                    "You already sent a friend request to {normalized}."
                ));
            }
            _ => {}
        }
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(u, s)| (u.to_string(), s.to_string()))
            .collect()
    }

    #[test]
    fn normalize_strips_and_lowercases() {
        assert_eq!(normalize_username("  @PD.BOI_1 "), "pd.boi_1");
        assert_eq!(normalize_username("AbC"), "abc");
        assert_eq!(normalize_username("@@x"), "x");
    }

    #[test]
    fn valid_usernames_pass() {
        assert_eq!(
            validate_friend_request("pd.boi_1", "me", &[]),
            Ok("pd.boi_1".to_string())
        );
        assert_eq!(
            validate_friend_request("@SomeUser", "me", &[]),
            Ok("someuser".to_string())
        );
        assert_eq!(
            validate_friend_request("a1", "me", &[]),
            Ok("a1".to_string())
        );
    }

    #[test]
    fn invalid_usernames_rejected() {
        let msg = "Usernames are 2-32 characters: letters, numbers, underscores and periods.";
        for bad in ["", "a", "   ", "has space", "héllo", "a".repeat(33).as_str(), "x@y"] {
            assert_eq!(
                validate_friend_request(bad, "me", &[]),
                Err(msg.to_string()),
                "input {bad:?}"
            );
        }
    }

    #[test]
    fn self_request_rejected() {
        assert_eq!(
            validate_friend_request("@Me_Name", "me_name", &[]),
            Err("You can't send a friend request to yourself.".to_string())
        );
    }

    #[test]
    fn duplicate_states_rejected() {
        let friends = pairs(&[
            ("buddy", "accepted"),
            ("incomer", "pending_incoming"),
            ("outgoer", "pending_outgoing"),
        ]);
        assert_eq!(
            validate_friend_request("buddy", "me", &friends),
            Err("You're already friends with that user!".to_string())
        );
        assert_eq!(
            validate_friend_request("INCOMER", "me", &friends),
            Err("That user already sent you a request. Check the Pending tab.".to_string())
        );
        assert_eq!(
            validate_friend_request("outgoer", "me", &friends),
            Err("You already sent a friend request to outgoer.".to_string())
        );
    }
}
