use openremote_auth::Role as Granted;
use openremote_media::Role;

pub(crate) const fn media_role(role: Granted) -> Role {
    match role {
        Granted::View => Role::View,
        Granted::Control => Role::Control,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn granted_roles_map_onto_session_roles_one_to_one() {
        assert_eq!(media_role(Granted::View), Role::View);
        assert_eq!(media_role(Granted::Control), Role::Control);
    }
}
