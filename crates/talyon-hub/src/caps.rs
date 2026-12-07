//! What a user may do: capabilities, and the built-in roles made of them.
//!
//! Every admin endpoint declares the one capability it needs (see
//! `api::routes`), and the guard checks it against the caller's role *as it is
//! in the database now*, on every request, so a demotion takes effect on the
//! next call whatever the caller's token says.
//!
//! A role is a named set of capabilities within one tenant. Four are built in
//! to every tenant (owner, admin, staff, customer); owners and anyone holding
//! `roles.manage` may add custom ones. Nobody can hand out a capability they
//! do not hold themselves, or touch a role or user above their own: see
//! [`above`].

use serde::Serialize;

/// Where a capability applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Inside the holder's own tenant (or, for a platform owner, the tenant
    /// they name).
    Tenant,
    /// Across tenants. Only roles in the platform tenant may hold these.
    Platform,
}

macro_rules! capabilities {
    ($($id:ident = $name:literal, $scope:ident, $what:literal;)*) => {
        /// A capability. The string form is what the API and the database use.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Cap { $($id,)* }

        impl Cap {
            pub const ALL: &'static [Cap] = &[$(Cap::$id,)*];
            pub fn name(self) -> &'static str { match self { $(Cap::$id => $name,)* } }
            pub fn scope(self) -> Scope { match self { $(Cap::$id => Scope::$scope,)* } }
            pub fn describe(self) -> &'static str { match self { $(Cap::$id => $what,)* } }
            pub fn parse(s: &str) -> Option<Cap> { match s { $($name => Some(Cap::$id),)* _ => None } }
        }
    };
}

capabilities! {
    UsersView = "users.view", Tenant, "See the brand's users, their accounts, grants and roles";
    UsersManage = "users.manage", Tenant, "Create customer logins; rename, disable or re-enable users no higher than yourself";
    UsersPromote = "users.promote", Tenant, "Give a user a role (only roles no higher than your own)";
    SessionsRevoke = "sessions.revoke", Tenant, "Sign a user out everywhere";
    RolesManage = "roles.manage", Tenant, "Create, edit and delete custom roles (only with capabilities you hold)";
    AccountsView = "accounts.view", Tenant, "See the brand's registered MT5 accounts";
    ChannelsGrant = "channels.grant", Tenant, "Grant or deny a channel to a customer";
    ChannelsLabel = "channels.label", Tenant, "Name the brand's channels";
    ChannelsTrailing = "channels.trailing", Tenant, "Allow or forbid trailing stops on a brand channel";
    ProfilesManage = "profiles.manage", Tenant, "Upload, list and delete native connection profiles";
    AuditView = "audit.view", Tenant, "Read the brand's audit log";
    BrandingManage = "branding.manage", Tenant, "Change the brand's name, colour, logo and whether sign-up is open";
    PushManage = "push.manage", Tenant, "See and remove users' registered push devices";
    SignalsViewAll = "signals.view_all", Tenant, "Receive every channel offered to the brand without a grant";
    LiveManage = "live.manage", Tenant, "Schedule, edit and cancel the brand's live calls, and see their join links";
    EventsManage = "events.manage", Tenant, "Create and edit the brand's hubs and events, and see who is going";
    TradersManage = "traders.manage", Tenant, "Edit trader profiles, avatars and learning paths";
    AppTestBuilds = "app.test_builds", Tenant, "Receive the brand's test builds of the apps before everyone else (Settings, Test builds)";
    TenantsManage = "tenants.manage", Platform, "Create, rename and suspend brands, make their first owners, and act inside any brand";
    ChannelsOffer = "channels.offer", Platform, "Offer a channel to a brand, or withdraw it";
    ChannelsManage = "channels.manage", Platform, "Edit and import the platform's channels, switch them on or off, and receive every channel";
    AuditViewAll = "audit.view_all", Platform, "Read every brand's audit log";
}

impl Serialize for Cap {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl Cap {
    /// Held by the owner from the start and handed out one person at a time:
    /// the built-in admin role does not get it. Test builds are unfinished,
    /// so whoever installs them is a choice, not a side effect of a role.
    pub fn owner_grants(self) -> bool {
        self == Cap::AppTestBuilds
    }
}

pub const OWNER: &str = "owner";
pub const ADMIN: &str = "admin";
pub const STAFF: &str = "staff";
pub const CUSTOMER: &str = "customer";

/// The built-in roles every tenant starts with: (key, name, capabilities).
/// The owner holds everything the tenant may hold and cannot be edited;
/// the customer role (which sign-up hands to anyone) always holds nothing;
/// admin and staff can be edited by someone holding `roles.manage`.
pub fn builtin(platform_tenant: bool) -> Vec<(&'static str, &'static str, Vec<Cap>)> {
    use Cap::*;
    let tenant_caps: Vec<Cap> = Cap::ALL
        .iter()
        .copied()
        .filter(|c| c.scope() == Scope::Tenant && !c.owner_grants())
        .collect();
    vec![
        (OWNER, "Owner", owner_caps(platform_tenant)),
        (ADMIN, "Admin", tenant_caps),
        (
            STAFF,
            "Staff",
            vec![
                UsersView,
                UsersManage,
                SessionsRevoke,
                AccountsView,
                ChannelsGrant,
                ProfilesManage,
            ],
        ),
        (CUSTOMER, "Customer", vec![]),
    ]
}

pub fn owner_caps(platform_tenant: bool) -> Vec<Cap> {
    Cap::ALL
        .iter()
        .copied()
        .filter(|c| platform_tenant || c.scope() == Scope::Tenant)
        .collect()
}

/// What an actor holds, for the rules below.
#[derive(Debug, Clone)]
pub struct Holder<'a> {
    pub caps: &'a [Cap],
    pub is_owner: bool,
}

/// Whether a role (its capabilities, and whether it is the owner role) sits
/// above `me`: it carries a capability I lack, or it is the owner role and I
/// am not an owner. Nobody may assign, edit, delete, or change the users of a
/// role above their own.
pub fn above(role_caps: &[Cap], role_is_owner: bool, me: &Holder) -> bool {
    (role_is_owner && !me.is_owner) || role_caps.iter().any(|c| !me.caps.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builds_start_with_the_owner_and_are_granted_from_there() {
        assert_eq!(Cap::parse("app.test_builds"), Some(Cap::AppTestBuilds));
        assert_eq!(Cap::AppTestBuilds.scope(), Scope::Tenant);
        for platform in [false, true] {
            for (key, _, caps) in builtin(platform) {
                assert_eq!(caps.contains(&Cap::AppTestBuilds), key == OWNER, "{key}");
            }
        }
    }

    #[test]
    fn owners_and_new_admins_may_turn_trailing_off_on_a_channel() {
        assert_eq!(Cap::parse("channels.trailing"), Some(Cap::ChannelsTrailing));
        assert_eq!(Cap::ChannelsTrailing.scope(), Scope::Tenant);
        assert!(owner_caps(false).contains(&Cap::ChannelsTrailing));
        let roles = builtin(false);
        let has = |key: &str| {
            roles
                .iter()
                .find(|r| r.0 == key)
                .unwrap()
                .2
                .contains(&Cap::ChannelsTrailing)
        };
        assert!(has(ADMIN));
        assert!(!has(STAFF) && !has(CUSTOMER));
    }

    #[test]
    fn names_round_trip_and_are_unique() {
        let mut names: Vec<_> = Cap::ALL.iter().map(|c| c.name()).collect();
        for c in Cap::ALL {
            assert_eq!(Cap::parse(c.name()), Some(*c));
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Cap::ALL.len());
    }

    #[test]
    fn only_the_platform_owner_holds_platform_capabilities() {
        assert!(owner_caps(true).contains(&Cap::TenantsManage));
        assert!(!owner_caps(false).contains(&Cap::TenantsManage));
        for (key, _, caps) in builtin(true) {
            if key != OWNER {
                assert!(caps.iter().all(|c| c.scope() == Scope::Tenant), "{key}");
            }
        }
    }

    #[test]
    fn a_role_is_above_you_when_it_holds_what_you_lack_or_is_the_owner() {
        let staff = builtin(false).into_iter().find(|r| r.0 == STAFF).unwrap().2;
        let admin = builtin(false).into_iter().find(|r| r.0 == ADMIN).unwrap().2;
        let me = Holder {
            caps: &staff,
            is_owner: false,
        };
        assert!(above(&admin, false, &me));
        assert!(!above(&staff, false, &me));
        assert!(!above(&[], false, &me));
        let me = Holder {
            caps: &admin,
            is_owner: false,
        };
        assert!(
            above(&owner_caps(false), true, &me),
            "an admin with every tenant capability is still below the owner"
        );
        let owner = owner_caps(false);
        assert!(!above(
            &owner,
            true,
            &Holder {
                caps: &owner,
                is_owner: true
            }
        ));
    }
}
