use std::collections::HashMap;

use chrono::{Duration, NaiveDate, Utc};
use rand::Rng;
use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::error::AppResult;
use crate::models::{
    Category, MenuItemRow, MenuItemView, OptionChoiceRow, OptionGroupRow, OptionGroupView,
    OrderItemRow, OrderRow, OrderView, Outlet,
};

const BILL_ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

pub fn generate_bill_code() -> String {
    let mut rng = rand::thread_rng();
    let mut chars = Vec::with_capacity(7);
    for i in 0..6 {
        if i == 3 {
            chars.push(b'-');
        }
        let idx = rng.gen_range(0..BILL_ALPHABET.len());
        chars.push(BILL_ALPHABET[idx]);
    }
    String::from_utf8(chars).unwrap_or_else(|_| "POS-001".to_string())
}

pub fn normalize_bill_code(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if clean.len() == 6 {
        format!("{}-{}", &clean[..3], &clean[3..])
    } else {
        clean
    }
}

pub fn outlet_business_date(utc_offset_minutes: i32) -> NaiveDate {
    (Utc::now() + Duration::minutes(i64::from(utc_offset_minutes))).date_naive()
}

pub async fn next_queue_code(
    tx: &mut Transaction<'_, Postgres>,
    outlet_id: Uuid,
    business_date: NaiveDate,
) -> AppResult<String> {
    let num: i32 = sqlx::query_scalar(
        r#"
        insert into public.daily_queue_counters (outlet_id, business_date, last_number)
        values ($1, $2, 1)
        on conflict (outlet_id, business_date)
        do update set last_number = public.daily_queue_counters.last_number + 1
        returning last_number
        "#,
    )
    .bind(outlet_id)
    .bind(business_date)
    .fetch_one(&mut **tx)
    .await?;

    Ok(format!("A-{num:03}"))
}

pub async fn load_catalog(
    db: &PgPool,
    outlet_id: Uuid,
    include_archived: bool,
) -> AppResult<(Vec<Category>, Vec<MenuItemView>)> {
    let categories = sqlx::query_as::<_, Category>(
        r#"
        select id, outlet_id, name, sort_order, is_active
        from public.categories
        where outlet_id = $1 and ($2 or is_active = true)
        order by sort_order asc, name asc
        "#,
    )
    .bind(outlet_id)
    .bind(include_archived)
    .fetch_all(db)
    .await?;

    let items = sqlx::query_as::<_, MenuItemRow>(
        r#"
        select id, outlet_id, category_id, name, description, price_idr, prep_minutes,
               photo_url, is_available, is_archived, sort_order
        from public.menu_items
        where outlet_id = $1 and ($2 or is_archived = false)
        order by sort_order asc, name asc
        "#,
    )
    .bind(outlet_id)
    .bind(include_archived)
    .fetch_all(db)
    .await?;

    let groups = sqlx::query_as::<_, OptionGroupRow>(
        r#"
        select id, menu_item_id, name, is_required, max_select, sort_order
        from public.option_groups
        where outlet_id = $1
        order by sort_order asc, name asc
        "#,
    )
    .bind(outlet_id)
    .fetch_all(db)
    .await?;

    let choices = sqlx::query_as::<_, OptionChoiceRow>(
        r#"
        select oc.id, oc.group_id, oc.name, oc.price_delta_idr, oc.is_available, oc.sort_order
        from public.option_choices oc
        join public.option_groups og on og.id = oc.group_id
        where og.outlet_id = $1
        order by oc.sort_order asc, oc.name asc
        "#,
    )
    .bind(outlet_id)
    .fetch_all(db)
    .await?;

    let mut choices_by_group: HashMap<Uuid, Vec<OptionChoiceRow>> = HashMap::new();
    for ch in choices {
        choices_by_group.entry(ch.group_id).or_default().push(ch);
    }

    let mut groups_by_item: HashMap<Uuid, Vec<OptionGroupView>> = HashMap::new();
    for g in groups {
        let ch = choices_by_group.remove(&g.id).unwrap_or_default();
        groups_by_item.entry(g.menu_item_id).or_default().push(OptionGroupView {
            id: g.id,
            name: g.name,
            is_required: g.is_required,
            max_select: g.max_select,
            choices: ch,
        });
    }

    let views = items
        .into_iter()
        .map(|it| {
            let option_groups = groups_by_item.remove(&it.id).unwrap_or_default();
            MenuItemView {
                id: it.id,
                category_id: it.category_id,
                name: it.name,
                description: it.description,
                price_idr: it.price_idr,
                prep_minutes: it.prep_minutes,
                photo_url: it.photo_url,
                is_available: it.is_available,
                sort_order: it.sort_order,
                option_groups,
            }
        })
        .collect();

    Ok((categories, views))
}

pub async fn attach_order_items(db: &PgPool, orders: Vec<OrderRow>) -> AppResult<Vec<OrderView>> {
    if orders.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = orders.iter().map(|o| o.id).collect();
    let items = sqlx::query_as::<_, OrderItemRow>(
        r#"
        select id, order_id, menu_item_id, item_name, unit_price_idr, quantity,
               line_total_idr, selected_options, item_note
        from public.order_items
        where order_id = any($1)
        order by id asc
        "#,
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;

    let mut by_order: HashMap<Uuid, Vec<OrderItemRow>> = HashMap::new();
    for item in items {
        by_order.entry(item.order_id).or_default().push(item);
    }

    Ok(orders
        .into_iter()
        .map(|order| {
            let order_items = by_order.remove(&order.id).unwrap_or_default();
            OrderView {
                order,
                items: order_items,
            }
        })
        .collect())
}

pub async fn get_outlet_by_id(db: &PgPool, outlet_id: Uuid) -> AppResult<Outlet> {
    let outlet = sqlx::query_as::<_, Outlet>(
        r#"
        select id, slug, display_name, address, phone, logo_url, brand_color,
               tax_bps, service_bps, accepting_orders, is_demo, utc_offset_minutes
        from public.outlets
        where id = $1
        "#,
    )
    .bind(outlet_id)
    .fetch_one(db)
    .await?;
    Ok(outlet)
}

pub async fn write_audit(
    db: &PgPool,
    outlet_id: Uuid,
    actor_staff_id: Option<Uuid>,
    action: &str,
    entity_type: &str,
    entity_id: &str,
    detail: Value,
) -> AppResult<()> {
    sqlx::query(
        r#"
        insert into public.audit_logs (outlet_id, actor_staff_id, action, entity_type, entity_id, detail)
        values ($1, $2, $3, $4, $5, $6)
        "#,
    )
    .bind(outlet_id)
    .bind(actor_staff_id)
    .bind(action)
    .bind(entity_type)
    .bind(entity_id)
    .bind(detail)
    .execute(db)
    .await?;
    Ok(())
}
