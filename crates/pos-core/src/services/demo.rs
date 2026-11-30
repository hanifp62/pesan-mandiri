//! Demo helpers (05 11, 3.9.1): the demo accounts printed on the demo login page.

use crate::api::DemoAccount;
use crate::config::{Config, DEMO_CASHIER_PIN, DEMO_KITCHEN_PIN, DEMO_OWNER_PIN};
use crate::domain::Role;

/// Demo accounts for the login page (5.2 `DemoAccount`): the fixed seed PINs of 3.9.1; empty
/// unless `POS_DEMO=true` (06 SEC-43: no staff names otherwise).
pub fn demo_accounts(cfg: &Config) -> Vec<DemoAccount> {
    if !cfg.demo {
        return Vec::new();
    }
    [
        (Role::Owner, "PEMILIK", DEMO_OWNER_PIN),
        (Role::Cashier, "KASIR", DEMO_CASHIER_PIN),
        (Role::Kitchen, "DAPUR", DEMO_KITCHEN_PIN),
    ]
    .into_iter()
    .map(|(role, code, pin)| DemoAccount {
        role_label: role.label_id().to_owned(),
        staff_code: code.to_owned(),
        pin: pin.to_owned(),
    })
    .collect()
}
