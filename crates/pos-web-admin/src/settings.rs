//! S8 Pengaturan (BUILD_SPEC 10.2 S8, 03 S8): one card per section, each saved on its own
//! button with the outlet's `expected_updated_at` (409 EDIT_CONFLICT with "Muat Ulang"). The
//! owner sees Operasional, Pembayaran, Pajak dan biaya layanan, Outlet, Layar antrean, Dapur,
//! Laporan, Staf and Keamanan; a manager sees the pause of Operasional, "Tes Suara di TV",
//! the limited Staf section and Perangkat ini (06 SEC-64; the services refuse the rest with 403
//! whatever the form). Payment keys and privileged staff changes need the owner PIN (06 SEC-42).

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::auth::{KnownDevice, StaffSession, user_agent_class};
use pos_core::http::{ClientIp, StaffForm};
use pos_core::services::{admin_staff, settings};
use pos_core::{
    AppError, AppState, ErrorCode, GatewayMode, LoginContext, OpeningHours, OutletSettings,
    OutletSettingsPatch, PauseRequest, PinResetRequest, ReduceMotion, RevokeAllRequest, Role,
    StaffId, StaffInput, StaffPatch, StaffView, TvTheme,
};
use pos_ui::StaffNav;
use pos_ui::components::{
    ButtonKind, ButtonSize, ButtonSpec, ChipKind, FieldKind, FieldSpec, SelectOption, SelectSpec,
    banner, button, dialog, select_field, status_chip, switch_plain, table_frame, text_field,
};
use pos_ui::copy as ui_copy;
use pos_ui::format::parse_percent_bp;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use serde::Deserialize;

use crate::copy;
use crate::form::Fields;
use crate::page::{
    Manager, PageCtx, Problems, View, error_banner, flash, page_error, see_other, with_flash,
};
use crate::parts::{hhmm, hidden, intent, rupiah, submit, submit_busy};

const PAGE: &str = "/staff/pengaturan";
const SCRIPT: &str = "js/settings.js";

/// Query of `/staff/pengaturan`: the flash key and, after "Tes Suara di TV", the number of
/// queue screens reached.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct SettingsQuery {
    #[serde(default)]
    ok: Option<String>,
    #[serde(default)]
    layar: Option<String>,
}

/// What the page shows above its sections after a redirect: the flash key and the TV count.
#[derive(Debug, Default, Clone, Copy)]
struct Flash<'a> {
    key: Option<&'a str>,
    screens: Option<u32>,
}

/// `GET /staff/pengaturan` (S8; sections by role).
pub(crate) async fn page(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    q: Result<Query<SettingsQuery>, QueryRejection>,
) -> Response {
    let q = q.map(|Query(v)| v).unwrap_or_default();
    let flash = Flash {
        key: q.ok.as_deref(),
        screens: q.layar.as_deref().and_then(|n| n.parse().ok()),
    };
    respond(&s, &who, &headers, flash, &Problems::default(), None).await
}

async fn respond(
    s: &AppState,
    who: &StaffSession,
    headers: &HeaderMap,
    flash: Flash<'_>,
    problems: &Problems,
    draft: Option<&Fields>,
) -> Response {
    let ctx = match PageCtx::load(s, who, headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let loaded = async {
        Ok::<_, AppError>((
            settings::outlet_settings(s, who).await?,
            admin_staff::list_staff(s, who).await?,
        ))
    }
    .await;
    let (outlet, staff) = match loaded {
        Ok(v) => v,
        Err(e) => return page_error(e).into_response(),
    };
    let tv_url = format!(
        "{}/tv/{}",
        s.config.public_base_url.as_str(),
        ctx.brief.outlet.slug
    );
    let view = SettingsView {
        ctx: &ctx,
        outlet: &outlet,
        staff: &staff,
        me: &who.staff_id,
        tv_url: &tv_url,
        problems,
        draft,
        flash,
    };
    let body = view.body();
    let island = serde_json::json!({ "copy": copy::js_settings() });
    ctx.render(
        View::new(StaffNav::Pengaturan, StaffNav::Pengaturan.title())
            .script(SCRIPT)
            .data(&island)
            .status(problems.status()),
        body,
    )
}

/// `POST /staff/pengaturan`: one `intent` per section (`pause`, `resume`, `hours`, `payment`,
/// `tax`, `outlet`, `display`, `tv-test`, `kitchen`, `report`, `staff-create`, `staff-update`,
/// `staff-active`, `staff-reset-pin`, `staff-unlock`, `revoke-all`).
pub(crate) async fn post(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    ip: ClientIp,
    known: Option<KnownDevice>,
    form: Result<StaffForm<Fields>, AppError>,
) -> Response {
    let f = match form {
        Ok(StaffForm(f)) => f,
        Err(e) => return page_error(e).into_response(),
    };
    let ctx = LoginContext {
        client_ip: ip.0,
        known_device: known,
        user_agent_class: user_agent_class(&headers),
    };
    let section = f.intent().to_owned();
    let outcome = run(&s, &who, &f, ctx, &section).await;
    match outcome {
        Ok(location) => see_other(&location),
        Err(p) => respond(&s, &who, &headers, Flash::default(), &p, Some(&f)).await,
    }
}

/// A section form's action: the page plus the section anchor, so a re-rendered page with
/// errors opens at the section that failed (no JS needed).
fn to(anchor: &str) -> String {
    format!("{PAGE}#{anchor}")
}

fn done(key: &str, anchor: &str) -> Result<String, Problems> {
    Ok(with_flash(PAGE, key, Some(anchor)))
}

/// The settings field id of a pos-core field name (`set-display_name`, `set-opening_hours`).
fn setting_id(name: &str) -> String {
    let base = name.split('[').next().unwrap_or(name);
    format!("set-{base}")
}

/// A settings failure in section `scope`: field messages under `set-*` ids, the PIN marked for
/// STEP_UP_REQUIRED, APPROVER_INVALID and STAFF_LOCKED.
fn section_problems(e: AppError, scope: &str) -> Problems {
    let code = e.error_code();
    let mut p = Problems::from_error(e, scope, setting_id);
    if let Some(message) = copy::pin_field_message(code, p.banner.as_ref()) {
        p.fields.push((format!("pin-{scope}"), message));
    }
    p
}

fn whole(f: &Fields, name: &str, scope: &str) -> Result<Option<i64>, Problems> {
    f.int(name)
        .map_err(|()| Problems::field(scope, &setting_id(name), copy::WHOLE_NUMBER))
}

fn expected(f: &Fields, scope: &str) -> Result<i64, Problems> {
    f.int("expected_updated_at").ok().flatten().ok_or_else(|| {
        Problems::from_error(
            AppError::coded(ErrorCode::InvalidRequest),
            scope,
            setting_id,
        )
    })
}

fn pin(f: &Fields) -> Option<String> {
    f.opt("step_up_pin").map(str::to_owned)
}

async fn patch(
    s: &AppState,
    who: &StaffSession,
    req: OutletSettingsPatch,
    ctx: LoginContext,
    scope: &str,
) -> Result<OutletSettings, Problems> {
    settings::patch_outlet_settings(s, who, req, ctx)
        .await
        .map_err(|e| section_problems(e, scope))
}

/// Reads the weekly hours: `hours_limited` off means always open (no rows, 3.7).
fn parse_hours(f: &Fields) -> Result<Vec<OpeningHours>, Problems> {
    if !f.flag("hours_limited") {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for day in 1u8..=7 {
        if !f.flag(&format!("day_{day}_open")) {
            continue;
        }
        let open = f.text(&format!("day_{day}_from")).trim().to_owned();
        let close = f.text(&format!("day_{day}_to")).trim().to_owned();
        let valid = matches!(
            (pos_core::time::parse_hhmm(&open), pos_core::time::parse_hhmm(&close)),
            (Some(o), Some(c)) if c > o
        );
        if !valid {
            return Err(Problems::field(
                "hours",
                &format!("day-{day}-to"),
                copy::HOURS_ERROR,
            ));
        }
        out.push(OpeningHours {
            weekday: day,
            open,
            close,
        });
    }
    // no rows means always open (3.7): "Batasi jam buka" with every day unchecked must not
    // silently become ordering around the clock
    if out.is_empty() {
        return Err(Problems::field(
            "hours",
            "set-opening_hours",
            copy::HOURS_NONE,
        ));
    }
    Ok(out)
}

fn staff_problems(e: AppError, scope: &str, prefix: &str) -> Problems {
    let code = e.error_code();
    let mut p = Problems::from_error(e, scope, |name| format!("{prefix}-{name}"));
    if let Some(message) = copy::pin_field_message(code, p.banner.as_ref()) {
        p.fields.push((format!("{prefix}-pin"), message));
    }
    p
}

fn role_of(raw: &str) -> Option<Role> {
    match raw {
        "owner" => Some(Role::Owner),
        "manager" => Some(Role::Manager),
        "cashier" => Some(Role::Cashier),
        "kitchen" => Some(Role::Kitchen),
        _ => None,
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one arm per section of the S8 page; each arm is a direct service call"
)]
async fn run(
    s: &AppState,
    who: &StaffSession,
    f: &Fields,
    ctx: LoginContext,
    section: &str,
) -> Result<String, Problems> {
    match section {
        "pause" => {
            let minutes = whole(f, "minutes", "operasional")?;
            settings::set_ordering_pause(
                s,
                who,
                PauseRequest {
                    paused: true,
                    minutes,
                },
            )
            .await
            .map_err(|e| section_problems(e, "operasional"))?;
            done(ui_copy::flash::ORDERING_PAUSED, "operasional")
        }
        "resume" => {
            settings::set_ordering_pause(
                s,
                who,
                PauseRequest {
                    paused: false,
                    minutes: None,
                },
            )
            .await
            .map_err(|e| section_problems(e, "operasional"))?;
            done(ui_copy::flash::ORDERING_RESUMED, "operasional")
        }
        "hours" => {
            let hours = parse_hours(f)?;
            let req = OutletSettingsPatch {
                opening_hours: Some(hours),
                expected_updated_at: expected(f, "hours")?,
                ..OutletSettingsPatch::default()
            };
            patch(s, who, req, ctx, "hours").await?;
            done(ui_copy::flash::OPERATIONAL_SAVED, "operasional")
        }
        "payment" => {
            let req = OutletSettingsPatch {
                qris_enabled: Some(f.flag("qris_enabled")),
                qris_merchant_name: Some(f.opt("qris_merchant_name").map(str::to_owned)),
                qris_expiry_minutes: whole(f, "qris_expiry_minutes", "payment")?,
                cash_bill_expiry_minutes: whole(f, "cash_bill_expiry_minutes", "payment")?,
                expected_updated_at: expected(f, "payment")?,
                step_up_pin: pin(f),
                ..OutletSettingsPatch::default()
            };
            patch(s, who, req, ctx, "payment").await?;
            done(ui_copy::flash::PAYMENT_SAVED, "pembayaran")
        }
        "tax" => {
            let rate = |name: &str| -> Result<i64, Problems> {
                let raw = f.text(name);
                if raw.trim().is_empty() {
                    return Ok(0);
                }
                parse_percent_bp(raw)
                    .map_err(|_| Problems::field("tax", &setting_id(name), copy::RATE_ERROR))
            };
            let (tax, service) = (rate("tax_rate_bp")?, rate("service_rate_bp")?);
            // from 0 to above 0 the buyer's total grows: the owner confirms first (03 S8.5,
            // AC-S8-03); the page script asks in a dialog, the form without JS with a checkbox
            if who.role == Role::Owner && tax + service > 0 && !f.flag("confirm_rates") {
                let stored = settings::outlet_settings(s, who)
                    .await
                    .map_err(|e| section_problems(e, "tax"))?;
                if stored.tax_rate_bp == 0 && stored.service_rate_bp == 0 {
                    return Err(Problems::field(
                        "tax",
                        "set-confirm_rates",
                        copy::TAX_CONFIRM_NEEDED,
                    ));
                }
            }
            let req = OutletSettingsPatch {
                tax_rate_bp: Some(tax),
                service_rate_bp: Some(service),
                expected_updated_at: expected(f, "tax")?,
                step_up_pin: pin(f),
                ..OutletSettingsPatch::default()
            };
            patch(s, who, req, ctx, "tax").await?;
            done(ui_copy::flash::TAX_SAVED, "pajak")
        }
        "outlet" => {
            let max = match f.opt("max_order_total") {
                None => None,
                Some(raw) => Some(pos_ui::format::parse_rupiah_input(raw).map_err(|e| {
                    Problems::field("outlet", "set-max_order_total", crate::menu::price_error(e))
                })?),
            };
            let req = OutletSettingsPatch {
                display_name: Some(f.text("display_name").to_owned()),
                address: Some(f.opt("address").map(str::to_owned)),
                pickup_instruction: Some(f.text("pickup_instruction").to_owned()),
                privacy_contact: Some(f.opt("privacy_contact").map(str::to_owned)),
                max_order_total: max,
                collect_nickname: Some(f.flag("collect_nickname")),
                expected_updated_at: expected(f, "outlet")?,
                step_up_pin: pin(f),
                ..OutletSettingsPatch::default()
            };
            patch(s, who, req, ctx, "outlet").await?;
            done(ui_copy::flash::OUTLET_SAVED, "outlet")
        }
        "display" => {
            let theme = if f.text("tv_theme") == "light" {
                TvTheme::Light
            } else {
                TvTheme::Dark
            };
            let motion = match f.text("tv_reduce_motion") {
                "on" => ReduceMotion::On,
                "off" => ReduceMotion::Off,
                _ => ReduceMotion::Auto,
            };
            let req = OutletSettingsPatch {
                tv_voice_enabled: Some(f.flag("tv_voice_enabled")),
                tv_new_order_chime: Some(f.flag("tv_new_order_chime")),
                tv_adaptive_volume: Some(f.flag("tv_adaptive_volume")),
                tv_theme: Some(theme),
                tv_safe_margin_permille: whole(f, "tv_safe_margin_permille", "display")?,
                tv_reduce_motion: Some(motion),
                tv_ready_ttl_minutes: whole(f, "tv_ready_ttl_minutes", "display")?,
                expected_updated_at: expected(f, "display")?,
                ..OutletSettingsPatch::default()
            };
            patch(s, who, req, ctx, "display").await?;
            done(ui_copy::flash::DISPLAY_SAVED, "layar")
        }
        "tv-test" => {
            let r = settings::tv_test_voice(s, who)
                .await
                .map_err(|e| section_problems(e, "display"))?;
            if r.delivered_to > 0 {
                Ok(format!(
                    "{PAGE}?ok={}&layar={}#layar",
                    ui_copy::flash::VOICE_TEST_SENT,
                    r.delivered_to
                ))
            } else {
                done(ui_copy::flash::VOICE_TEST_NO_DISPLAY, "layar")
            }
        }
        "kitchen" => {
            let req = OutletSettingsPatch {
                kitchen_warn_minutes: whole(f, "kitchen_warn_minutes", "kitchen")?,
                kitchen_critical_minutes: whole(f, "kitchen_critical_minutes", "kitchen")?,
                kitchen_show_nickname: Some(f.flag("kitchen_show_nickname")),
                expected_updated_at: expected(f, "kitchen")?,
                ..OutletSettingsPatch::default()
            };
            patch(s, who, req, ctx, "kitchen").await?;
            done(ui_copy::flash::KITCHEN_SAVED, "dapur")
        }
        "report" => {
            let req = OutletSettingsPatch {
                sdg_card_enabled: Some(f.flag("sdg_card_enabled")),
                sdg_grams_per_100_sheets: Some(whole(f, "sdg_grams_per_100_sheets", "report")?),
                expected_updated_at: expected(f, "report")?,
                ..OutletSettingsPatch::default()
            };
            patch(s, who, req, ctx, "report").await?;
            done(ui_copy::flash::REPORT_SETTINGS_SAVED, "laporan")
        }
        "staff-create" => {
            let scope = "staff-new";
            if f.text("pin") != f.text("pin_again") {
                return Err(Problems::field(
                    scope,
                    "staff-new-pin_again",
                    copy::PIN_MISMATCH,
                ));
            }
            let role = role_of(f.text("role"))
                .ok_or_else(|| Problems::field(scope, "staff-new-role", copy::ROLE_NEEDED))?;
            let req = StaffInput {
                display_name: f.text("display_name").to_owned(),
                staff_code: f.text("staff_code").trim().to_ascii_uppercase(),
                role,
                pin: f.text("pin").to_owned(),
                step_up_pin: pin(f),
            };
            let view = admin_staff::create_staff(s, who, req, ctx)
                .await
                .map_err(|e| staff_problems(e, scope, "staff-new"))?;
            Ok(with_flash(
                PAGE,
                ui_copy::flash::STAFF_CREATED,
                Some(&format!("staff-{}", view.id)),
            ))
        }
        "staff-update" | "staff-active" | "staff-reset-pin" | "staff-unlock" => {
            let Some(id) = StaffId::parse(f.text("staff_id")) else {
                return Err(Problems::from_error(
                    AppError::coded(ErrorCode::NotFound),
                    "staff",
                    setting_id,
                ));
            };
            let scope = format!("staff:{id}");
            let prefix = format!("staff-{id}");
            let anchor = format!("staff-{id}");
            match section {
                "staff-update" => {
                    let req = StaffPatch {
                        display_name: f.opt("display_name").map(str::to_owned),
                        staff_code: f.opt("staff_code").map(|c| c.to_ascii_uppercase()),
                        role: role_of(f.text("role")),
                        is_active: None,
                        step_up_pin: pin(f),
                    };
                    admin_staff::patch_staff(s, who, &id, req, ctx)
                        .await
                        .map_err(|e| staff_problems(e, &scope, &prefix))?;
                    done(ui_copy::flash::STAFF_SAVED, &anchor)
                }
                "staff-active" => {
                    let req = StaffPatch {
                        is_active: Some(f.flag("active")),
                        step_up_pin: pin(f),
                        ..StaffPatch::default()
                    };
                    admin_staff::patch_staff(s, who, &id, req, ctx)
                        .await
                        .map_err(|e| staff_problems(e, &scope, &prefix))?;
                    done(ui_copy::flash::STAFF_SAVED, &anchor)
                }
                "staff-reset-pin" => {
                    if f.text("new_pin") != f.text("new_pin_again") {
                        return Err(Problems::field(
                            &scope,
                            &format!("{prefix}-new_pin_again"),
                            copy::PIN_MISMATCH,
                        ));
                    }
                    let req = PinResetRequest {
                        new_pin: f.text("new_pin").to_owned(),
                    };
                    admin_staff::reset_staff_pin(s, who, &id, req)
                        .await
                        .map_err(|e| staff_problems(e, &scope, &prefix))?;
                    done(ui_copy::flash::STAFF_PIN_RESET, &anchor)
                }
                _ => {
                    admin_staff::unlock_staff(s, who, &id)
                        .await
                        .map_err(|e| staff_problems(e, &scope, &prefix))?;
                    done(ui_copy::flash::STAFF_UNLOCKED, &anchor)
                }
            }
        }
        "revoke-all" => {
            pos_core::services::auth::revoke_all_sessions(
                s,
                who,
                RevokeAllRequest {
                    step_up_pin: pin(f),
                },
                ctx,
            )
            .await
            .map_err(|e| section_problems(e, "security"))?;
            done(ui_copy::flash::SESSIONS_REVOKED, "keamanan")
        }
        _ => Err(Problems::from_error(
            AppError::coded(ErrorCode::InvalidRequest),
            "",
            setting_id,
        )),
    }
}

struct SettingsView<'a> {
    ctx: &'a PageCtx,
    outlet: &'a OutletSettings,
    staff: &'a [StaffView],
    me: &'a StaffId,
    tv_url: &'a str,
    problems: &'a Problems,
    draft: Option<&'a Fields>,
    flash: Flash<'a>,
}

/// One owner section: `(anchor, heading)`.
const OWNER_SECTIONS: [(&str, &str); 9] = [
    ("operasional", copy::SEC_OPERATIONAL),
    ("pembayaran", copy::SEC_PAYMENT),
    ("pajak", copy::SEC_TAX),
    ("outlet", copy::SEC_OUTLET),
    ("layar", copy::SEC_DISPLAY),
    ("dapur", copy::SEC_KITCHEN),
    ("laporan", copy::SEC_REPORT),
    ("staf", copy::SEC_STAFF),
    ("keamanan", copy::SEC_SECURITY),
];

/// The manager's sections.
const MANAGER_SECTIONS: [(&str, &str); 3] = [
    ("operasional", copy::SEC_OPERATIONAL),
    ("layar", copy::SEC_DISPLAY),
    ("staf", copy::SEC_STAFF),
];

impl SettingsView<'_> {
    fn owner(&self) -> bool {
        self.ctx.is_owner()
    }

    /// The value a field shows: the draft after a failed save of `scope`, else the stored one.
    fn value(&self, scope: &str, name: &str, stored: String) -> String {
        match self.draft.filter(|_| self.problems.is(scope)) {
            Some(f) => f.text(name).to_owned(),
            None => stored,
        }
    }

    fn checked(&self, scope: &str, name: &str, stored: bool) -> bool {
        match self.draft.filter(|_| self.problems.is(scope)) {
            Some(f) => f.flag(name),
            None => stored,
        }
    }

    fn err(&self, scope: &str, id: &str) -> Option<&str> {
        self.problems.of(id).filter(|_| self.problems.is(scope))
    }

    fn banner_for(&self, scope: &str) -> Markup {
        html! {
            @if let Some(e) = self.problems.banner.as_ref().filter(|_| self.problems.is(scope)) {
                (error_banner(e, &format!("{PAGE}#{}", anchor_of(scope))))
            }
        }
    }

    /// `true` when this page shows section `anchor` for this role.
    fn shows_section(&self, anchor: &str) -> bool {
        let sections: &[(&str, &str)] = if self.owner() {
            &OWNER_SECTIONS
        } else {
            &MANAGER_SECTIONS
        };
        sections.iter().any(|(a, _)| *a == anchor)
    }

    /// `true` when this page shows the form of `scope` for this role and these staff rows, so
    /// its banner and field messages render there. A section of the other role (a 403 for an
    /// owner section sent by a manager) or a staff row this role no longer lists (the owner
    /// changed that person's role meanwhile) has no place on the page: see
    /// [`Self::unplaced_problems`].
    fn renders(&self, scope: &str) -> bool {
        if scope.is_empty() {
            return false;
        }
        if let Some(id) = scope.strip_prefix("staff:") {
            return self.staff.iter().any(|st| st.id.as_str() == id);
        }
        self.shows_section(anchor_of(scope))
    }

    /// The messages of a failed form that this page does not show (see [`Self::renders`]), so
    /// they are never dropped: at the top of the form's section when that section is shown
    /// (`place` = its anchor; the form posted to that anchor, so the page opens there, in view
    /// without JavaScript), else at the top of the page (`place` = `None`). The error banner,
    /// else each field message as a banner line.
    fn unplaced_problems(&self, place: Option<&str>) -> Markup {
        let scope = self.problems.scope.as_str();
        if self.renders(scope) {
            return html! {};
        }
        let home = Some(anchor_of(scope)).filter(|a| !scope.is_empty() && self.shows_section(a));
        if home != place {
            return html! {};
        }
        let reload = place.map_or_else(|| PAGE.to_owned(), |a| format!("{PAGE}#{a}"));
        html! {
            @if let Some(e) = &self.problems.banner {
                (error_banner(e, &reload))
            } @else {
                @for (_, message) in &self.problems.fields {
                    div class="adm-alert" {
                        (pos_ui::components::banner(ChipKind::Danger, Icon::WarningCircle, message, None, None))
                    }
                }
            }
        }
    }

    fn body(&self) -> Markup {
        let sections: &[(&str, &str)] = if self.owner() {
            &OWNER_SECTIONS
        } else {
            &MANAGER_SECTIONS
        };
        html! {
            div class="adm-page adm-settings" data-page="settings" {
                @if self.flash.key.is_some_and(|k| flash_section(k).is_none()) { (flash(self.flash.key)) }
                (self.unplaced_problems(None))
                div class="adm-settings-layout" {
                    nav class="adm-toc" aria-label=(copy::ON_THIS_PAGE) {
                        p class="adm-toc-title" { (copy::ON_THIS_PAGE) }
                        ul class="list-plain" role="list" {
                            @for (anchor, label) in sections {
                                li { a href=(format!("#{anchor}")) { (label) } }
                            }
                            li { a href="#perangkat" { (copy::SEC_DEVICE) } }
                        }
                    }
                    div class="adm-sections stack-lg" {
                        (self.operational())
                        @if self.owner() {
                            (self.payment())
                            (self.tax())
                            (self.outlet_section())
                        }
                        (self.display())
                        @if self.owner() {
                            (self.kitchen())
                            (self.report())
                        }
                        (self.staff_section())
                        @if self.owner() { (self.security()) }
                        (self.device())
                    }
                }
            }
        }
    }

    fn section(&self, id: &str, heading: &str, body: Markup) -> Markup {
        let title = format!("{id}-title");
        html! {
            section class="adm-card adm-section" id=(id) aria-labelledby=(title) data-section=(id) {
                div class="cluster-between" {
                    h2 class="adm-card-title" id=(title) tabindex="-1" { (heading) }
                    span class="chip chip-warning" data-dirty hidden {
                        (icon_with(Icon::PencilSimple, IconWeight::Regular, IconSize::Xs, None)) (copy::UNSAVED)
                    }
                }
                (self.section_flash(id))
                (self.unplaced_problems(Some(id)))
                (body)
            }
        }
    }

    /// The flash of the save that redirected here, inside the section it belongs to: the page
    /// opens at that section, so the confirmation is in view without JavaScript.
    fn section_flash(&self, id: &str) -> Markup {
        let Some(key) = self.flash.key.filter(|k| flash_section(k) == Some(id)) else {
            return html! {};
        };
        match self.flash.screens.filter(|n| *n > 0) {
            Some(n) if key == ui_copy::flash::VOICE_TEST_SENT => {
                crate::page::flash_text(&copy::fill(copy::TV_SENT, &[("n", &n.to_string())]))
            }
            _ => flash(Some(key)),
        }
    }

    fn csrf_expected(&self) -> Markup {
        html! {
            (self.ctx.csrf_field())
            (hidden("expected_updated_at", &self.outlet.updated_at.to_string()))
        }
    }

    fn owner_pin(&self, scope: &str, help: &str) -> Markup {
        let id = format!("pin-{scope}");
        text_field(&FieldSpec {
            id: &id,
            name: "step_up_pin",
            label: copy::OWNER_PIN,
            kind: FieldKind::Pin,
            help: Some(help),
            maxlength: Some(6),
            inputmode: Some("numeric"),
            autocomplete: Some("off"),
            error: self.err(scope, &id),
            ..FieldSpec::default()
        })
    }

    fn save(&self, label: &str) -> Markup {
        html! {
            div class="adm-form-footer" {
                (submit_busy(label, ButtonKind::Primary, copy::SAVING))
                p class="field-help" data-pristine hidden { (copy::NO_CHANGES) }
            }
        }
    }

    fn ordering_line(&self) -> String {
        let o = self.outlet;
        let offset = o.utc_offset_minutes;
        if o.ordering_paused {
            return match o.ordering_paused_until {
                Some(until) if until > self.ctx.now => copy::paused_until(&hhmm(until, offset)),
                Some(_) | None => copy::ORDERING_PAUSED.to_owned(),
            };
        }
        if o.opening_hours.is_empty()
            || pos_core::time::is_open(&o.opening_hours, self.ctx.now, offset)
        {
            return copy::ORDERING_OPEN.to_owned();
        }
        match pos_core::time::next_open_at(&o.opening_hours, self.ctx.now, offset) {
            Some(at) => {
                let day = pos_core::time::local_weekday_minute(at, offset)
                    .ok()
                    .and_then(|(w, _)| {
                        copy::WEEKDAYS
                            .get(usize::from(w).saturating_sub(1))
                            .copied()
                    })
                    .unwrap_or_default();
                copy::closed_until(day, &hhmm(at, offset))
            }
            None => copy::CLOSED.to_owned(),
        }
    }

    fn operational(&self) -> Markup {
        let o = self.outlet;
        let paused = o.ordering_paused;
        let limited = self.checked("hours", "hours_limited", !o.opening_hours.is_empty());
        // "Batasi jam buka" without an open day: the switch carries the error (focus lands on it)
        let no_day = self.err("hours", "set-opening_hours").is_some();
        html! {
            (self.section("operasional", copy::SEC_OPERATIONAL, html! {
                (self.banner_for("operasional"))
                div class="adm-status-line" {
                    @if paused {
                        (status_chip(ChipKind::Warning, Icon::Prohibit, ui_copy::QR_ORDERS_CLOSED))
                    } @else {
                        (status_chip(ChipKind::Success, Icon::CheckCircle, copy::ORDERING_ACTIVE))
                    }
                    p data-ordering-line { (self.ordering_line()) }
                }
                div class="cluster adm-pause" {
                    @if paused {
                        form method="post" action=(to("operasional")) class="adm-inline" {
                            (self.ctx.csrf_field()) (intent("resume"))
                            (submit(copy::RESUME, ButtonKind::Primary))
                        }
                    } @else {
                        @for m in [15i64, 30, 60] {
                            form method="post" action=(to("operasional")) class="adm-inline" {
                                (self.ctx.csrf_field()) (intent("pause")) (hidden("minutes", &m.to_string()))
                                (submit(&copy::pause_for(m), ButtonKind::Secondary))
                            }
                        }
                        form method="post" action=(to("operasional")) class="adm-inline" {
                            (self.ctx.csrf_field()) (intent("pause"))
                            (submit(copy::PAUSE_OPEN_ENDED, ButtonKind::Secondary))
                        }
                    }
                }
                @if self.owner() {
                    form class="stack adm-hours" method="post" action=(to("operasional")) novalidate data-section-form {
                        (self.csrf_expected())
                        (intent("hours"))
                        (self.banner_for("hours"))
                        h3 class="adm-subtitle" { (copy::HOURS) }
                        label class="switch switch-row" for="hours-limited" {
                            input class="switch-input" id="hours-limited" type="checkbox" role="switch" name="hours_limited" value="1" checked[limited] data-hours-limited
                                aria-invalid=[no_day.then_some("true")] aria-describedby=[no_day.then_some("hours-error")];
                            span class="switch-text" {
                                span class="switch-label" { (copy::LIMIT_HOURS) }
                                span class="field-help" { (copy::HOURS_HELP) }
                            }
                        }
                        div class="adm-hours-grid" data-hours-grid {
                            @for (i, day) in copy::WEEKDAYS.iter().enumerate() {
                                (self.day_row(u8::try_from(i + 1).unwrap_or(1), day))
                            }
                        }
                        @if let Some(msg) = self.problems.fields.iter().find(|(id, _)| id.starts_with("day-") || id == "set-opening_hours").map(|(_, m)| m).filter(|_| self.problems.is("hours")) {
                            p class="field-error" id="hours-error" role="alert" { (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Sm, None)) span { (msg) } }
                        }
                        button class="btn btn-ghost" type="button" data-copy-monday hidden { (copy::COPY_MONDAY) }
                        (self.save(copy::SAVE_OPERATIONAL))
                    }
                }
            }))
        }
    }

    fn day_row(&self, day: u8, name: &str) -> Markup {
        let stored = self.outlet.opening_hours.iter().find(|h| h.weekday == day);
        let open_name = format!("day_{day}_open");
        let from_name = format!("day_{day}_from");
        let to_name = format!("day_{day}_to");
        let open = self.checked(
            "hours",
            &open_name,
            stored.is_some() || self.outlet.opening_hours.is_empty(),
        );
        let from = self.value(
            "hours",
            &from_name,
            stored.map_or_else(|| "08:00".to_owned(), |h| h.open.clone()),
        );
        let to = self.value(
            "hours",
            &to_name,
            stored.map_or_else(|| "21:00".to_owned(), |h| h.close.clone()),
        );
        let from_id = format!("day-{day}-from");
        let to_id = format!("day-{day}-to");
        let invalid = self.err("hours", &to_id).is_some();
        html! {
            div class="adm-day" data-day=(day) {
                label class="adm-check adm-day-name" {
                    input type="checkbox" name=(open_name) value="1" checked[open] data-day-open aria-label=(copy::open_on(name));
                    span { (name) }
                }
                label class="sr-only" for=(from_id) { (copy::opens_at(name)) }
                input class="input adm-time" type="time" id=(from_id) name=(from_name) value=(from) step="60" data-day-from;
                span class="adm-day-sep" aria-hidden="true" { "sampai" }
                label class="sr-only" for=(to_id) { (copy::closes_at(name)) }
                input class="input adm-time" type="time" id=(to_id) name=(to_name) value=(to) step="60" data-day-to
                    aria-invalid=[invalid.then_some("true")];
            }
        }
    }

    fn payment(&self) -> Markup {
        let o = self.outlet;
        let scope = "payment";
        html! {
            (self.section("pembayaran", copy::SEC_PAYMENT, html! {
                (self.banner_for(scope))
                div class="adm-status-line" {
                    span class="adm-strong" { (copy::PAYMENT_MODE) }
                    @match o.gateway.kind {
                        GatewayMode::Simulator => {
                            (status_chip(ChipKind::Warning, Icon::Flask, copy::SIMULATOR_MODE))
                        }
                        GatewayMode::Midtrans => {
                            (status_chip(ChipKind::Success, Icon::CheckCircle,
                                &copy::connected_key(o.midtrans_key_hint.as_deref().unwrap_or("????"))))
                            @if let Some(env) = &o.gateway.environment { span class="text-caption text-muted" { (env) } }
                        }
                    }
                }
                p class="text-muted" {
                    @match o.gateway.kind {
                        GatewayMode::Simulator => { (copy::SIMULATOR_NOTE) }
                        GatewayMode::Midtrans => { (copy::MIDTRANS_NOTE) }
                    }
                    " " (copy::GATEWAY_CONFIG_NOTE)
                }
                form class="stack" method="post" action=(to("pembayaran")) novalidate data-section-form {
                    (self.csrf_expected())
                    (intent(scope))
                    (switch_field("qris_enabled", copy::QRIS_ENABLED, self.checked(scope, "qris_enabled", o.qris_enabled)))
                    (text_field(&FieldSpec {
                        id: "set-qris_merchant_name", name: "qris_merchant_name", label: copy::MERCHANT_NAME,
                        value: Some(&self.value(scope, "qris_merchant_name", o.qris_merchant_name.clone().unwrap_or_default())),
                        help: Some(copy::MERCHANT_HELP), maxlength: Some(60), autocomplete: Some("off"),
                        error: self.err(scope, "set-qris_merchant_name"),
                        ..FieldSpec::default()
                    }))
                    div class="adm-two" {
                        (text_field(&FieldSpec {
                            id: "set-qris_expiry_minutes", name: "qris_expiry_minutes", label: copy::QRIS_EXPIRY,
                            value: Some(&self.value(scope, "qris_expiry_minutes", o.qris_expiry_minutes.to_string())),
                            kind: FieldKind::Number, help: Some(copy::QRIS_EXPIRY_HELP), maxlength: Some(2),
                            error: self.err(scope, "set-qris_expiry_minutes"),
                            ..FieldSpec::default()
                        }))
                        (text_field(&FieldSpec {
                            id: "set-cash_bill_expiry_minutes", name: "cash_bill_expiry_minutes", label: copy::CASH_EXPIRY,
                            value: Some(&self.value(scope, "cash_bill_expiry_minutes", o.cash_bill_expiry_minutes.to_string())),
                            kind: FieldKind::Number, help: Some(copy::CASH_EXPIRY_HELP), maxlength: Some(3),
                            error: self.err(scope, "set-cash_bill_expiry_minutes"),
                            ..FieldSpec::default()
                        }))
                    }
                    (self.owner_pin(scope, copy::OWNER_PIN_HELP))
                    (self.save(copy::SAVE_PAYMENT))
                }
            }))
        }
    }

    fn tax(&self) -> Markup {
        let o = self.outlet;
        let scope = "tax";
        let pct = |bp: i64| {
            pos_ui::format::percent_label(bp)
                .trim_end_matches('%')
                .to_owned()
        };
        let example = 50_000
            + pos_core::money::apply_rate_bp(50_000, o.tax_rate_bp).unwrap_or(0)
            + pos_core::money::apply_rate_bp(50_000, o.service_rate_bp).unwrap_or(0);
        let any_rate = o.tax_rate_bp > 0 || o.service_rate_bp > 0;
        html! {
            (self.section("pajak", copy::SEC_TAX, html! {
                (self.banner_for(scope))
                form class="stack" method="post" action=(to("pajak")) novalidate data-section-form data-tax-form
                    data-tax=(o.tax_rate_bp) data-service=(o.service_rate_bp) {
                    (self.csrf_expected())
                    (intent(scope))
                    div class="adm-two" {
                        (text_field(&FieldSpec {
                            id: "set-tax_rate_bp", name: "tax_rate_bp", label: copy::TAX_RATE,
                            value: Some(&self.value(scope, "tax_rate_bp", pct(o.tax_rate_bp))),
                            help: Some(copy::RATE_HELP), maxlength: Some(5), inputmode: Some("decimal"),
                            error: self.err(scope, "set-tax_rate_bp"),
                            ..FieldSpec::default()
                        }))
                        (text_field(&FieldSpec {
                            id: "set-service_rate_bp", name: "service_rate_bp", label: copy::SERVICE_RATE,
                            value: Some(&self.value(scope, "service_rate_bp", pct(o.service_rate_bp))),
                            help: Some(copy::RATE_HELP), maxlength: Some(5), inputmode: Some("decimal"),
                            error: self.err(scope, "set-service_rate_bp"),
                            ..FieldSpec::default()
                        }))
                    }
                    p class="adm-read-as" data-tax-example aria-live="polite" { (copy::rate_example(&rupiah(example))) }
                    div class="adm-caution" data-tax-warning hidden[!any_rate] {
                        (banner(ChipKind::Warning, Icon::Warning, copy::TAX_WARNING, Some(copy::TAX_EFFECT), None))
                    }
                    @if !any_rate {
                        @let error = self.err(scope, "set-confirm_rates");
                        // without JavaScript the confirmation of 03 S8.5 is this checkbox; the
                        // page script asks in the dialog below instead
                        div class="field adm-confirm-rates" data-confirm-rates {
                            label class="adm-check" for="set-confirm_rates" {
                                input type="checkbox" id="set-confirm_rates" name="confirm_rates" value="1"
                                    checked[self.checked(scope, "confirm_rates", false)]
                                    aria-invalid=[error.map(|_| "true")]
                                    aria-describedby=[error.map(|_| "set-confirm_rates-error")];
                                span { (copy::TAX_CONFIRM_LABEL) }
                            }
                            @if let Some(m) = error {
                                p class="field-error" id="set-confirm_rates-error" { (m) }
                            }
                        }
                    }
                    (self.owner_pin(scope, copy::OWNER_PIN_HELP))
                    (self.save(copy::SAVE_TAX))
                }
                @if !any_rate {
                    (dialog("tax-confirm", copy::TAX_CONFIRM_TITLE, html! {
                        p data-tax-confirm-body { (copy::fill(copy::TAX_CONFIRM_BODY, &[("total", &rupiah(example))])) }
                    }, html! {
                        button class="btn btn-secondary" type="button" data-dialog-close data-tax-cancel { (copy::CANCEL) }
                        button class="btn btn-primary" type="button" data-tax-confirm { (copy::TAX_CONFIRM_ACTION) }
                    }))
                }
            }))
        }
    }

    fn outlet_section(&self) -> Markup {
        let o = self.outlet;
        let scope = "outlet";
        html! {
            (self.section("outlet", copy::SEC_OUTLET, html! {
                (self.banner_for(scope))
                form class="stack" method="post" action=(to("outlet")) novalidate data-section-form {
                    (self.csrf_expected())
                    (intent(scope))
                    (text_field(&FieldSpec {
                        id: "set-display_name", name: "display_name", label: copy::OUTLET_NAME,
                        value: Some(&self.value(scope, "display_name", o.display_name.clone())),
                        help: Some(copy::OUTLET_NAME_NOTE), required: true, maxlength: Some(60), autocomplete: Some("off"),
                        error: self.err(scope, "set-display_name"),
                        ..FieldSpec::default()
                    }))
                    (text_field(&FieldSpec {
                        id: "set-address", name: "address", label: copy::ADDRESS,
                        value: Some(&self.value(scope, "address", o.address.clone().unwrap_or_default())),
                        kind: FieldKind::TextArea { rows: 2 }, help: Some(copy::ADDRESS_HELP), maxlength: Some(200),
                        error: self.err(scope, "set-address"),
                        ..FieldSpec::default()
                    }))
                    (text_field(&FieldSpec {
                        id: "set-pickup_instruction", name: "pickup_instruction", label: copy::PICKUP,
                        value: Some(&self.value(scope, "pickup_instruction", o.pickup_instruction.clone())),
                        kind: FieldKind::TextArea { rows: 2 }, help: Some(copy::PICKUP_HELP), required: true, maxlength: Some(160),
                        error: self.err(scope, "set-pickup_instruction"),
                        ..FieldSpec::default()
                    }))
                    (text_field(&FieldSpec {
                        id: "set-privacy_contact", name: "privacy_contact", label: copy::PRIVACY_CONTACT,
                        value: Some(&self.value(scope, "privacy_contact", o.privacy_contact.clone().unwrap_or_default())),
                        help: Some(copy::PRIVACY_CONTACT_HELP), maxlength: Some(120), autocomplete: Some("off"),
                        error: self.err(scope, "set-privacy_contact"),
                        ..FieldSpec::default()
                    }))
                    (text_field(&FieldSpec {
                        id: "set-max_order_total", name: "max_order_total", label: copy::MAX_TOTAL,
                        value: Some(&self.value(scope, "max_order_total", o.max_order_total.to_string())),
                        kind: FieldKind::Money, help: Some(copy::MAX_TOTAL_HELP),
                        error: self.err(scope, "set-max_order_total"),
                        ..FieldSpec::default()
                    }))
                    (switch_field("collect_nickname", copy::COLLECT_NICKNAME, self.checked(scope, "collect_nickname", o.collect_nickname)))
                    p class="field-help" { (copy::COLLECT_NICKNAME_NOTE) }
                    (self.owner_pin(scope, copy::OUTLET_PIN_HELP))
                    (self.save(copy::SAVE_OUTLET))
                }
            }))
        }
    }

    fn display(&self) -> Markup {
        let o = self.outlet;
        let scope = "display";
        let theme = self.value(
            scope,
            "tv_theme",
            match o.tv_theme {
                TvTheme::Dark => "dark",
                TvTheme::Light => "light",
            }
            .to_owned(),
        );
        let motion = self.value(
            scope,
            "tv_reduce_motion",
            match o.tv_reduce_motion {
                ReduceMotion::Auto => "auto",
                ReduceMotion::On => "on",
                ReduceMotion::Off => "off",
            }
            .to_owned(),
        );
        let margin = self.value(
            scope,
            "tv_safe_margin_permille",
            o.tv_safe_margin_permille.to_string(),
        );
        let themes = [
            SelectOption {
                value: "dark",
                label: copy::THEME_DARK,
                disabled: false,
            },
            SelectOption {
                value: "light",
                label: copy::THEME_LIGHT,
                disabled: false,
            },
        ];
        let motions = [
            SelectOption {
                value: "auto",
                label: copy::MOTION_AUTO,
                disabled: false,
            },
            SelectOption {
                value: "on",
                label: copy::MOTION_ON,
                disabled: false,
            },
            SelectOption {
                value: "off",
                label: copy::MOTION_OFF,
                disabled: false,
            },
        ];
        let margins = [
            SelectOption {
                value: "0",
                label: "0%",
                disabled: false,
            },
            SelectOption {
                value: "25",
                label: "2,5%",
                disabled: false,
            },
            SelectOption {
                value: "50",
                label: "5%",
                disabled: false,
            },
        ];
        html! {
            (self.section("layar", copy::SEC_DISPLAY, html! {
                (self.banner_for(scope))
                div class="adm-tv-link stack stack-sm" {
                    p class="field-label" id="tv-url-label" { (copy::TV_URL) }
                    div class="cluster" {
                        code class="adm-url" id="tv-url" { (self.tv_url) }
                        button class="btn btn-ghost" type="button" data-copy-url="tv-url" hidden {
                            (icon_with(Icon::Copy, IconWeight::Regular, IconSize::Sm, None)) (copy::COPY_LINK)
                        }
                    }
                }
                form method="post" action=(to("layar")) data-tv-test {
                    (self.ctx.csrf_field()) (intent("tv-test"))
                    (button(&ButtonSpec::new(copy::TV_TEST).kind(ButtonKind::Secondary).submit().icon(Icon::SpeakerHigh).busy_label(copy::SENDING)))
                }
                @if self.owner() {
                    form class="stack" method="post" action=(to("layar")) novalidate data-section-form {
                        (self.csrf_expected())
                        (intent(scope))
                        (switch_field("tv_voice_enabled", copy::TV_VOICE, self.checked(scope, "tv_voice_enabled", o.tv_voice_enabled)))
                        p class="field-help" { (copy::TV_VOICE_HELP) }
                        (switch_field("tv_new_order_chime", copy::TV_CHIME, self.checked(scope, "tv_new_order_chime", o.tv_new_order_chime)))
                        (switch_field("tv_adaptive_volume", copy::TV_ADAPTIVE, self.checked(scope, "tv_adaptive_volume", o.tv_adaptive_volume)))
                        div class="adm-two" {
                            (select_field(&SelectSpec { id: "set-tv_theme", name: "tv_theme", label: copy::TV_THEME, options: &themes, selected: Some(&theme), ..SelectSpec::default() }))
                            (select_field(&SelectSpec { id: "set-tv_reduce_motion", name: "tv_reduce_motion", label: copy::TV_MOTION, options: &motions, selected: Some(&motion), ..SelectSpec::default() }))
                        }
                        div class="adm-two" {
                            (select_field(&SelectSpec { id: "set-tv_safe_margin_permille", name: "tv_safe_margin_permille", label: copy::TV_MARGIN, options: &margins, selected: Some(&margin), help: Some(copy::TV_MARGIN_HELP), error: self.err(scope, "set-tv_safe_margin_permille"), ..SelectSpec::default() }))
                            (text_field(&FieldSpec {
                                id: "set-tv_ready_ttl_minutes", name: "tv_ready_ttl_minutes", label: copy::TV_TTL,
                                value: Some(&self.value(scope, "tv_ready_ttl_minutes", o.tv_ready_ttl_minutes.to_string())),
                                kind: FieldKind::Number, help: Some(copy::TV_TTL_HELP), maxlength: Some(2),
                                error: self.err(scope, "set-tv_ready_ttl_minutes"),
                                ..FieldSpec::default()
                            }))
                        }
                        (self.save(copy::SAVE_DISPLAY))
                    }
                }
            }))
        }
    }

    fn kitchen(&self) -> Markup {
        let o = self.outlet;
        let scope = "kitchen";
        html! {
            (self.section("dapur", copy::SEC_KITCHEN, html! {
                (self.banner_for(scope))
                form class="stack" method="post" action=(to("dapur")) novalidate data-section-form {
                    (self.csrf_expected())
                    (intent(scope))
                    div class="adm-two" {
                        (text_field(&FieldSpec {
                            id: "set-kitchen_warn_minutes", name: "kitchen_warn_minutes", label: copy::WARN_MINUTES,
                            value: Some(&self.value(scope, "kitchen_warn_minutes", o.kitchen_warn_minutes.to_string())),
                            kind: FieldKind::Number, maxlength: Some(3), error: self.err(scope, "set-kitchen_warn_minutes"),
                            ..FieldSpec::default()
                        }))
                        (text_field(&FieldSpec {
                            id: "set-kitchen_critical_minutes", name: "kitchen_critical_minutes", label: copy::CRIT_MINUTES,
                            value: Some(&self.value(scope, "kitchen_critical_minutes", o.kitchen_critical_minutes.to_string())),
                            kind: FieldKind::Number, help: Some(copy::SLA_HELP), maxlength: Some(3),
                            error: self.err(scope, "set-kitchen_critical_minutes"),
                            ..FieldSpec::default()
                        }))
                    }
                    (switch_field("kitchen_show_nickname", copy::KITCHEN_NICKNAME, self.checked(scope, "kitchen_show_nickname", o.kitchen_show_nickname)))
                    p class="field-help" { (copy::KITCHEN_NICKNAME_HELP) }
                    (self.save(copy::SAVE_KITCHEN))
                }
            }))
        }
    }

    fn report(&self) -> Markup {
        let o = self.outlet;
        let scope = "report";
        html! {
            (self.section("laporan", copy::SEC_REPORT, html! {
                (self.banner_for(scope))
                form class="stack" method="post" action=(to("laporan")) novalidate data-section-form {
                    (self.csrf_expected())
                    (intent(scope))
                    (switch_field("sdg_card_enabled", copy::SDG_SWITCH, self.checked(scope, "sdg_card_enabled", o.sdg_card_enabled)))
                    p class="field-help" { (copy::SDG_SWITCH_HELP) }
                    (text_field(&FieldSpec {
                        id: "set-sdg_grams_per_100_sheets", name: "sdg_grams_per_100_sheets", label: copy::SDG_GRAMS_FIELD,
                        value: Some(&self.value(scope, "sdg_grams_per_100_sheets", o.sdg_grams_per_100_sheets.map(|g| g.to_string()).unwrap_or_default())),
                        kind: FieldKind::Number, help: Some(copy::SDG_GRAMS_HELP), maxlength: Some(4),
                        error: self.err(scope, "set-sdg_grams_per_100_sheets"),
                        ..FieldSpec::default()
                    }))
                    (self.save(copy::SAVE_REPORT))
                }
            }))
        }
    }

    fn role_options(&self) -> Vec<SelectOption<'static>> {
        let roles: &[Role] = if self.owner() {
            &[Role::Owner, Role::Manager, Role::Cashier, Role::Kitchen]
        } else {
            &[Role::Cashier, Role::Kitchen]
        };
        roles
            .iter()
            .map(|r| SelectOption {
                value: r.as_str(),
                label: ui_copy::role_label(*r),
                disabled: false,
            })
            .collect()
    }

    fn staff_section(&self) -> Markup {
        let scope = "staff-new";
        let roles = self.role_options();
        let failed = self.problems.is(scope);
        let new_value = |name: &str| {
            self.draft
                .filter(|_| failed)
                .map(|f| f.text(name).to_owned())
        };
        html! {
            (self.section("staf", copy::SEC_STAFF, html! {
                @if !self.owner() { p class="text-muted" { (copy::MANAGER_STAFF_NOTE) } }
                (self.banner_for("staff"))
                @if self.staff.is_empty() {
                    p class="text-muted" { (copy::NO_STAFF) }
                } @else {
                    (table_frame(copy::SEC_STAFF, html! {
                        tr {
                            th scope="col" { (copy::STAFF_NAME) }
                            th scope="col" { (copy::STAFF_ROLE) }
                            th scope="col" { (copy::STAFF_CODE) }
                            th scope="col" { (copy::STATUS) }
                            th scope="col" { (copy::ACTION) }
                        }
                    }, html! {
                        @for st in self.staff { (self.staff_row(st, &roles)) }
                    }))
                }
                details class="adm-disclosure adm-add-staff" open[failed] id="tambah-staf" {
                    summary class="btn btn-secondary" {
                        (icon_with(Icon::Plus, IconWeight::Regular, IconSize::Sm, None)) (copy::ADD_STAFF)
                    }
                    div class="adm-disclosure-body" {
                        (self.banner_for(scope))
                        form class="stack" method="post" action=(to("staf")) novalidate data-staff-form {
                            (self.ctx.csrf_field())
                            (intent("staff-create"))
                            div class="adm-two" {
                                (text_field(&FieldSpec {
                                    id: "staff-new-display_name", name: "display_name", label: copy::STAFF_NAME,
                                    value: new_value("display_name").as_deref(), help: Some(copy::STAFF_NAME_HELP),
                                    required: true, maxlength: Some(40), autocomplete: Some("off"),
                                    error: self.err(scope, "staff-new-display_name"),
                                    ..FieldSpec::default()
                                }))
                                (text_field(&FieldSpec {
                                    id: "staff-new-staff_code", name: "staff_code", label: copy::STAFF_CODE,
                                    value: new_value("staff_code").as_deref(), help: Some(copy::STAFF_CODE_HELP),
                                    required: true, maxlength: Some(12), autocomplete: Some("off"),
                                    error: self.err(scope, "staff-new-staff_code"),
                                    ..FieldSpec::default()
                                }))
                            }
                            (select_field(&SelectSpec {
                                id: "staff-new-role", name: "role", label: copy::STAFF_ROLE, options: &roles,
                                selected: new_value("role").as_deref().or(Some("cashier")), help: Some(copy::ROLE_HELP),
                                required: true, error: self.err(scope, "staff-new-role"),
                                ..SelectSpec::default()
                            }))
                            div class="adm-two" {
                                (pin_field("staff-new-pin", "pin", copy::INITIAL_PIN, Some(copy::PIN_HELP), self.err(scope, "staff-new-pin")))
                                (pin_field("staff-new-pin_again", "pin_again", copy::REPEAT_PIN, None, self.err(scope, "staff-new-pin_again")))
                            }
                            @if self.owner() {
                                (pin_field("staff-new-pin-owner", "step_up_pin", copy::OWNER_PIN, Some(copy::GRANT_NOTE), self.err(scope, "staff-new-pin")))
                            }
                            (submit_busy(copy::SAVE_STAFF, ButtonKind::Primary, copy::SAVING))
                        }
                    }
                }
            }))
        }
    }

    fn staff_row(&self, st: &StaffView, roles: &[SelectOption<'static>]) -> Markup {
        let id = st.id.as_str();
        let scope = format!("staff:{id}");
        let prefix = format!("staff-{id}");
        let failed = self.problems.is(&scope);
        let mine = st.id == *self.me;
        let locked = st.locked_until.filter(|t| *t > self.ctx.now);
        let offset = self.outlet.utc_offset_minutes;
        let value = |name: &str, stored: &str| -> String {
            self.draft
                .filter(|_| failed)
                .map_or_else(|| stored.to_owned(), |f| f.text(name).to_owned())
        };
        html! {
            tr id=(prefix) {
                th scope="row" {
                    (st.display_name)
                    @if mine { span class="text-caption text-muted" { " \u{b7} " (copy::THIS_ACCOUNT) } }
                }
                td { (ui_copy::role_label(st.role)) }
                td class="adm-code" { (st.staff_code) }
                td {
                    @if let Some(t) = locked {
                        (status_chip(ChipKind::Warning, Icon::Lock, &copy::locked_until(&hhmm(t, offset))))
                    } @else if st.is_active {
                        (status_chip(ChipKind::Success, Icon::CheckCircle, copy::ACTIVE))
                    } @else {
                        (status_chip(ChipKind::Neutral, Icon::Prohibit, copy::INACTIVE))
                    }
                }
                td {
                    div class="adm-row-actions" {
                        @if let Some(e) = self.problems.banner.as_ref().filter(|_| failed) {
                            (error_banner(e, &format!("{PAGE}#{prefix}")))
                        }
                        details class="adm-disclosure" open[failed && self.draft.is_some_and(|f| f.intent() == "staff-update")] {
                            summary class="btn btn-ghost" aria-label=(format!("{} {}", copy::EDIT_STAFF, st.display_name)) { (copy::EDIT_STAFF) }
                            div class="adm-disclosure-body" {
                                form class="stack stack-sm" method="post" action=(to("staf")) novalidate {
                                    (self.ctx.csrf_field()) (intent("staff-update")) (hidden("staff_id", id))
                                    (text_field(&FieldSpec {
                                        id: &format!("{prefix}-display_name"), name: "display_name", label: copy::STAFF_NAME,
                                        value: Some(&value("display_name", &st.display_name)), required: true, maxlength: Some(40),
                                        error: self.err(&scope, &format!("{prefix}-display_name")), autocomplete: Some("off"),
                                        ..FieldSpec::default()
                                    }))
                                    (text_field(&FieldSpec {
                                        id: &format!("{prefix}-staff_code"), name: "staff_code", label: copy::STAFF_CODE,
                                        value: Some(&value("staff_code", &st.staff_code)), required: true, maxlength: Some(12),
                                        error: self.err(&scope, &format!("{prefix}-staff_code")), autocomplete: Some("off"),
                                        ..FieldSpec::default()
                                    }))
                                    @if !mine {
                                        (select_field(&SelectSpec {
                                            id: &format!("{prefix}-role"), name: "role", label: copy::STAFF_ROLE, options: roles,
                                            selected: Some(&value("role", st.role.as_str())),
                                            error: self.err(&scope, &format!("{prefix}-role")),
                                            ..SelectSpec::default()
                                        }))
                                    }
                                    @if self.owner() && !mine {
                                        (pin_field(&format!("{prefix}-pin"), "step_up_pin", copy::OWNER_PIN, Some(copy::GRANT_NOTE), self.err(&scope, &format!("{prefix}-pin"))))
                                    }
                                    (submit(copy::SAVE_STAFF_CHANGES, ButtonKind::Secondary))
                                }
                            }
                        }
                        @if st.role == Role::Owner {
                            // an owner PIN is reset only through the server CLI (06 SEC-42)
                            p class="field-help adm-owner-pin" { (if mine { copy::OWNER_PIN_OWN } else { copy::OWNER_PIN_CLI }) }
                        } @else {
                            details class="adm-disclosure" open[failed && self.draft.is_some_and(|f| f.intent() == "staff-reset-pin")] {
                                summary class="btn btn-ghost" aria-label=(format!("{} {}", copy::RESET_PIN, st.display_name)) { (copy::RESET_PIN) }
                                div class="adm-disclosure-body" {
                                    form class="stack stack-sm" method="post" action=(to("staf")) novalidate {
                                        (self.ctx.csrf_field()) (intent("staff-reset-pin")) (hidden("staff_id", id))
                                        p class="field-help" { (copy::RESET_NOTE) }
                                        (pin_field(&format!("{prefix}-new_pin"), "new_pin", copy::NEW_PIN, Some(copy::PIN_HELP), self.err(&scope, &format!("{prefix}-new_pin"))))
                                        (pin_field(&format!("{prefix}-new_pin_again"), "new_pin_again", copy::REPEAT_NEW_PIN, None, self.err(&scope, &format!("{prefix}-new_pin_again"))))
                                        (submit(copy::SAVE_NEW_PIN, ButtonKind::Secondary))
                                    }
                                }
                            }
                        }
                        @if locked.is_some() {
                            form class="adm-inline" method="post" action=(to("staf")) {
                                (self.ctx.csrf_field()) (intent("staff-unlock")) (hidden("staff_id", id))
                                (submit(copy::UNLOCK, ButtonKind::Secondary))
                            }
                        }
                        @if !mine {
                            form class="adm-inline" method="post" action=(to("staf")) {
                                (self.ctx.csrf_field()) (intent("staff-active")) (hidden("staff_id", id))
                                (hidden("active", if st.is_active { "0" } else { "1" }))
                                (submit(if st.is_active { copy::DEACTIVATE } else { copy::ACTIVATE },
                                    if st.is_active { ButtonKind::DangerGhost } else { ButtonKind::Secondary }))
                            }
                        }
                    }
                }
            }
        }
    }

    fn security(&self) -> Markup {
        let scope = "security";
        html! {
            (self.section("keamanan", copy::SEC_SECURITY, html! {
                (self.banner_for(scope))
                p { (copy::REVOKE_ALL_BODY) }
                form class="stack" method="post" action=(to("keamanan")) novalidate {
                    (self.ctx.csrf_field())
                    (intent("revoke-all"))
                    (self.owner_pin(scope, copy::REVOKE_PIN_HELP))
                    div {
                        (button(&ButtonSpec::new(copy::REVOKE_ALL).kind(ButtonKind::Danger).size(ButtonSize::Large).submit().busy_label(copy::SAVING)))
                    }
                }
            }))
        }
    }

    fn device(&self) -> Markup {
        html! {
            section class="adm-card adm-section" id="perangkat" aria-labelledby="perangkat-title" {
                h2 class="adm-card-title" id="perangkat-title" tabindex="-1" { (copy::SEC_DEVICE) }
                p class="text-muted" { (ui_copy::DEVICE_PREFS_NOTE) " " (copy::DEVICE_THEME_NOTE) }
                fieldset class="fieldset pref-group" {
                    legend { (copy::PAPER) }
                    div class="pref-options" {
                        @for (value, label) in [("58", ui_copy::PAPER_58), ("80", ui_copy::PAPER_80), ("auto", ui_copy::PAPER_AUTO)] {
                            label class="pref-option" {
                                input type="radio" name="s8-paper-width" value=(value) data-pref="paper_width" checked[value == "auto"];
                                (label)
                            }
                        }
                    }
                }
                label class="switch switch-row" {
                    input class="switch-input" type="checkbox" role="switch" data-pref="ticket_sound" checked;
                    span class="switch-text" {
                        span class="switch-label" { (ui_copy::TICKET_SOUND) }
                        span class="field-help" { (ui_copy::TICKET_SOUND_HELP) }
                    }
                }
                label class="switch switch-row" {
                    input class="switch-input" type="checkbox" role="switch" data-pref="shortcuts" checked;
                    span class="switch-text" {
                        span class="switch-label" { (ui_copy::SINGLE_KEY_SHORTCUTS) }
                        span class="field-help" { (ui_copy::SINGLE_KEY_SHORTCUTS_HELP) }
                    }
                }
                (button(&ButtonSpec::new(ui_copy::DEVICE_PREFS).kind(ButtonKind::Ghost).icon(Icon::SlidersHorizontal).data(&[("dialog-open", "pm-prefs")])))
            }
        }
    }
}

/// The section of a failed `scope` (for the "Muat Ulang" anchor).
fn anchor_of(scope: &str) -> &'static str {
    match scope {
        "operasional" | "hours" => "operasional",
        "payment" => "pembayaran",
        "tax" => "pajak",
        "outlet" => "outlet",
        "display" => "layar",
        "kitchen" => "dapur",
        "report" => "laporan",
        "security" => "keamanan",
        _ => "staf",
    }
}

/// The section a flash key of this page belongs to (its redirect anchor).
fn flash_section(key: &str) -> Option<&'static str> {
    use ui_copy::flash as f;
    let section = match key {
        f::OPERATIONAL_SAVED | f::ORDERING_PAUSED | f::ORDERING_RESUMED => "operasional",
        f::PAYMENT_SAVED => "pembayaran",
        f::TAX_SAVED => "pajak",
        f::OUTLET_SAVED => "outlet",
        f::DISPLAY_SAVED | f::VOICE_TEST_SENT | f::VOICE_TEST_NO_DISPLAY => "layar",
        f::KITCHEN_SAVED => "dapur",
        f::REPORT_SETTINGS_SAVED => "laporan",
        f::STAFF_CREATED | f::STAFF_SAVED | f::STAFF_PIN_RESET | f::STAFF_UNLOCKED => "staf",
        f::SESSIONS_REVOKED => "keamanan",
        _ => return None,
    };
    Some(section)
}

/// A labelled switch (`role="switch"`) posting `name=1` when on.
fn switch_field(name: &str, label: &str, checked: bool) -> Markup {
    switch_plain(name, label, checked)
}

fn pin_field(id: &str, name: &str, label: &str, help: Option<&str>, error: Option<&str>) -> Markup {
    text_field(&FieldSpec {
        id,
        name,
        label,
        kind: FieldKind::Pin,
        help,
        error,
        maxlength: Some(6),
        inputmode: Some("numeric"),
        autocomplete: Some("off"),
        ..FieldSpec::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting_ids_drop_indexes() {
        assert_eq!(setting_id("display_name"), "set-display_name");
        assert_eq!(setting_id("opening_hours[3]"), "set-opening_hours");
    }

    #[test]
    fn hours_off_means_always_open_and_bad_ranges_are_named() {
        let off = Fields::from_pairs(&[
            ("day_1_open", "1"),
            ("day_1_from", "08:00"),
            ("day_1_to", "21:00"),
        ]);
        assert_eq!(parse_hours(&off).unwrap(), Vec::new());
        let on = Fields::from_pairs(&[
            ("hours_limited", "1"),
            ("day_1_open", "1"),
            ("day_1_from", "08:00"),
            ("day_1_to", "21:00"),
            ("day_2_from", "08:00"),
            ("day_2_to", "21:00"),
        ]);
        let hours = parse_hours(&on).unwrap();
        assert_eq!(hours.len(), 1, "an unticked day is closed");
        assert_eq!(
            (
                hours[0].weekday,
                hours[0].open.as_str(),
                hours[0].close.as_str()
            ),
            (1, "08:00", "21:00")
        );
        let bad = Fields::from_pairs(&[
            ("hours_limited", "1"),
            ("day_3_open", "1"),
            ("day_3_from", "21:00"),
            ("day_3_to", "08:00"),
        ]);
        assert_eq!(
            parse_hours(&bad).unwrap_err().of("day-3-to"),
            Some(copy::HOURS_ERROR)
        );
    }

    #[test]
    fn roles_parse_from_their_values() {
        assert_eq!(role_of("kitchen"), Some(Role::Kitchen));
        assert_eq!(role_of("Owner"), None);
    }
}
