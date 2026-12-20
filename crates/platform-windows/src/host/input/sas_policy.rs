const SERVICES: u32 = 1;
const SERVICES_AND_EASE_OF_ACCESS: u32 = 3;

pub(crate) fn services_may_send_sas(software_sas_generation: Option<u32>) -> bool {
    matches!(
        software_sas_generation,
        Some(SERVICES | SERVICES_AND_EASE_OF_ACCESS)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_policy_that_names_services_lets_the_service_send_ctrl_alt_del() {
        let cases = [
            (None, false),
            (Some(0), false),
            (Some(1), true),
            (Some(2), false),
            (Some(3), true),
            (Some(4), false),
        ];
        for (policy, allowed) in cases {
            assert_eq!(services_may_send_sas(policy), allowed, "{policy:?}");
        }
    }
}
