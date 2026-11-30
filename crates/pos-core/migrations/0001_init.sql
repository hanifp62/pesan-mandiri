-- Pesan Mandiri, initial schema (SQLite >= 3.38, STRICT tables). BUILD_SPEC section 3.1 (corrected from 05 4.2).
-- Conventions: ids are TEXT uuid v4 (36 chars, lowercase, hyphenated); money is INTEGER whole rupiah;
-- rates are INTEGER basis points; timestamps are INTEGER unix milliseconds UTC; booleans are
-- INTEGER 0/1; business_date is TEXT 'YYYY-MM-DD' in outlet local time.
-- Every tenant row carries organization_id + outlet_id, tied together by a composite FK to
-- outlets(id, organization_id) so a row can never point at another tenant's parent.

CREATE TABLE organizations (
    id          TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    name        TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE outlets (
    id                        TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id           TEXT    NOT NULL REFERENCES organizations (id),
    slug                      TEXT    NOT NULL UNIQUE
                                      CHECK (length(slug) BETWEEN 3 AND 40 AND slug NOT GLOB '*[^a-z0-9-]*'),
    name                      TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    address                   TEXT    CHECK (address IS NULL OR length(address) <= 200),
    -- outlet contact for privacy requests, shown on /privasi (06 SEC-86); business contact, not customer data
    privacy_contact           TEXT    CHECK (privacy_contact IS NULL OR length(privacy_contact) BETWEEN 3 AND 120),
    utc_offset_minutes        INTEGER NOT NULL DEFAULT 420 CHECK (utc_offset_minutes BETWEEN -720 AND 840),
    is_active                 INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    is_demo                   INTEGER NOT NULL DEFAULT 0 CHECK (is_demo IN (0, 1)),
    ordering_paused           INTEGER NOT NULL DEFAULT 0 CHECK (ordering_paused IN (0, 1)),
    -- NULL with ordering_paused = 1 means paused until staff resumes
    ordering_paused_until     INTEGER,
    qris_enabled              INTEGER NOT NULL DEFAULT 1 CHECK (qris_enabled IN (0, 1)),
    qris_expiry_minutes       INTEGER NOT NULL DEFAULT 15 CHECK (qris_expiry_minutes BETWEEN 5 AND 30),
    -- payee name customers see in their e-wallet after scanning (entered by the owner; required for QRIS)
    qris_merchant_name        TEXT    CHECK (qris_merchant_name IS NULL OR length(qris_merchant_name) BETWEEN 1 AND 60),
    cash_bill_expiry_minutes  INTEGER NOT NULL DEFAULT 30 CHECK (cash_bill_expiry_minutes BETWEEN 10 AND 120),
    tax_rate_bp               INTEGER NOT NULL DEFAULT 0 CHECK (tax_rate_bp BETWEEN 0 AND 2500),
    service_rate_bp           INTEGER NOT NULL DEFAULT 0 CHECK (service_rate_bp BETWEEN 0 AND 2500),
    -- per-order ceiling (06 SEC-08); also below the QRIS per-transaction limits of the acquirer
    max_order_total           INTEGER NOT NULL DEFAULT 5000000 CHECK (max_order_total BETWEEN 10000 AND 10000000),
    queue_prefix_dine_in      TEXT    NOT NULL DEFAULT 'A' CHECK (queue_prefix_dine_in GLOB '[A-Z]'),
    queue_prefix_takeaway     TEXT    NOT NULL DEFAULT 'Q' CHECK (queue_prefix_takeaway GLOB '[A-Z]'),
    pickup_instruction        TEXT    NOT NULL
                                      DEFAULT 'Ambil sendiri di konter saat nomormu dipanggil.'
                                      CHECK (length(pickup_instruction) BETWEEN 1 AND 160),
    brand_action_color        TEXT    NOT NULL DEFAULT '#C2410C'
                                      CHECK (brand_action_color GLOB '#[0-9A-F][0-9A-F][0-9A-F][0-9A-F][0-9A-F][0-9A-F]'),
    logo_path                 TEXT    CHECK (logo_path IS NULL OR length(logo_path) <= 120),
    -- queue TV settings (04 sections 3, 4, 5, 7)
    tv_voice_enabled          INTEGER NOT NULL DEFAULT 1 CHECK (tv_voice_enabled IN (0, 1)),
    tv_new_order_chime        INTEGER NOT NULL DEFAULT 1 CHECK (tv_new_order_chime IN (0, 1)),
    tv_adaptive_volume        INTEGER NOT NULL DEFAULT 1 CHECK (tv_adaptive_volume IN (0, 1)),
    tv_theme                  TEXT    NOT NULL DEFAULT 'dark' CHECK (tv_theme IN ('dark', 'light')),
    -- overscan safe margin in permille of the stage width: 0, 25 (2,5%) or 50 (5%)
    tv_safe_margin_permille   INTEGER NOT NULL DEFAULT 0 CHECK (tv_safe_margin_permille IN (0, 25, 50)),
    tv_reduce_motion          TEXT    NOT NULL DEFAULT 'auto' CHECK (tv_reduce_motion IN ('auto', 'on', 'off')),
    tv_ready_ttl_minutes      INTEGER NOT NULL DEFAULT 15 CHECK (tv_ready_ttl_minutes BETWEEN 5 AND 60),
    sdg_card_enabled          INTEGER NOT NULL DEFAULT 0 CHECK (sdg_card_enabled IN (0, 1)),
    -- measured on site (weigh 100 order slips); NULL means show sheet counts only, never invent grams
    sdg_grams_per_100_sheets  INTEGER CHECK (sdg_grams_per_100_sheets IS NULL
                                             OR sdg_grams_per_100_sheets BETWEEN 1 AND 5000),
    -- 0 hides the nickname field and discards any submitted nickname (06 SEC-84)
    collect_nickname          INTEGER NOT NULL DEFAULT 1 CHECK (collect_nickname IN (0, 1)),
    kitchen_warn_minutes      INTEGER NOT NULL DEFAULT 8 CHECK (kitchen_warn_minutes BETWEEN 1 AND 120),
    kitchen_critical_minutes  INTEGER NOT NULL DEFAULT 12 CHECK (kitchen_critical_minutes BETWEEN 2 AND 180),
    -- 1 prints the customer nickname on kitchen tickets; default off (06 SEC-58, data minimization)
    kitchen_show_nickname     INTEGER NOT NULL DEFAULT 0 CHECK (kitchen_show_nickname IN (0, 1)),
    created_at                INTEGER NOT NULL,
    updated_at                INTEGER NOT NULL,
    UNIQUE (id, organization_id),
    CHECK (queue_prefix_dine_in <> queue_prefix_takeaway),
    CHECK (kitchen_critical_minutes > kitchen_warn_minutes),
    CHECK (ordering_paused = 1 OR ordering_paused_until IS NULL)
) STRICT;
CREATE INDEX outlets_organization ON outlets (organization_id);

-- weekly opening hours in outlet local time; an outlet with no rows is always open
CREATE TABLE outlet_opening_hours (
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    weekday          INTEGER NOT NULL CHECK (weekday BETWEEN 1 AND 7), -- ISO 8601: 1 = Senin, 7 = Minggu
    open_minute      INTEGER NOT NULL CHECK (open_minute BETWEEN 0 AND 1439),
    close_minute     INTEGER NOT NULL CHECK (close_minute BETWEEN 1 AND 1440),
    PRIMARY KEY (outlet_id, weekday, open_minute),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    CHECK (close_minute > open_minute)
) STRICT, WITHOUT ROWID;

CREATE TABLE dining_tables (
    id                   TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id      TEXT    NOT NULL,
    outlet_id            TEXT    NOT NULL,
    number               INTEGER NOT NULL CHECK (number BETWEEN 1 AND 999),
    label                TEXT    NOT NULL CHECK (length(label) BETWEEN 1 AND 20),
    qr_token             TEXT    NOT NULL UNIQUE CHECK (length(qr_token) = 16),
    qr_token_rotated_at  INTEGER NOT NULL,
    is_active            INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id)
) STRICT;
CREATE UNIQUE INDEX dining_tables_active_number ON dining_tables (outlet_id, number) WHERE is_active = 1;
CREATE UNIQUE INDEX dining_tables_active_label ON dining_tables (outlet_id, label) WHERE is_active = 1;

CREATE TABLE dining_table_token_history (
    qr_token         TEXT    NOT NULL PRIMARY KEY CHECK (length(qr_token) = 16),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    table_id         TEXT    NOT NULL,
    revoked_at       INTEGER NOT NULL,
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (table_id, outlet_id) REFERENCES dining_tables (id, outlet_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE categories (
    id               TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    name             TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 30),
    sort_order       INTEGER NOT NULL DEFAULT 0,
    archived_at      INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id)
) STRICT;
CREATE UNIQUE INDEX categories_live_name ON categories (outlet_id, name) WHERE archived_at IS NULL;

CREATE TABLE menu_items (
    id               TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    category_id      TEXT    NOT NULL,
    name             TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    description      TEXT    CHECK (description IS NULL OR length(description) <= 140),
    price            INTEGER NOT NULL CHECK (price BETWEEN 0 AND 10000000),
    -- server re-encoded JPEG renditions, each named "<its own random uuid>.jpg" (detail 720 px, thumb 288 px)
    photo_path       TEXT    CHECK (photo_path IS NULL OR (length(photo_path) = 40 AND photo_path GLOB '*.jpg'
                                    AND substr(photo_path, 1, 36) NOT GLOB '*[^0-9a-f-]*')),
    photo_thumb_path TEXT    CHECK (photo_thumb_path IS NULL OR (length(photo_thumb_path) = 40
                                    AND photo_thumb_path GLOB '*.jpg'
                                    AND substr(photo_thumb_path, 1, 36) NOT GLOB '*[^0-9a-f-]*')),
    prep_minutes     INTEGER CHECK (prep_minutes IS NULL OR prep_minutes BETWEEN 1 AND 120),
    is_available     INTEGER NOT NULL DEFAULT 1 CHECK (is_available IN (0, 1)),
    -- when is_available last changed (new-day "masih Habis sejak kemarin" reminder, 03 S4)
    availability_changed_at INTEGER NOT NULL,
    sort_order       INTEGER NOT NULL DEFAULT 0,
    archived_at      INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (category_id, outlet_id) REFERENCES categories (id, outlet_id),
    CHECK ((photo_path IS NULL) = (photo_thumb_path IS NULL))
) STRICT;
CREATE INDEX menu_items_listing ON menu_items (outlet_id, category_id, sort_order);
CREATE UNIQUE INDEX menu_items_live_name ON menu_items (outlet_id, name) WHERE archived_at IS NULL;

CREATE TABLE option_groups (
    id               TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    name             TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 30),
    min_select       INTEGER NOT NULL DEFAULT 0 CHECK (min_select BETWEEN 0 AND 10),
    max_select       INTEGER NOT NULL DEFAULT 1 CHECK (max_select BETWEEN 1 AND 10),
    sort_order       INTEGER NOT NULL DEFAULT 0,
    archived_at      INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    CHECK (max_select >= min_select)
) STRICT;
CREATE UNIQUE INDEX option_groups_live_name ON option_groups (outlet_id, name) WHERE archived_at IS NULL;

CREATE TABLE options (
    id               TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    group_id         TEXT    NOT NULL,
    name             TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 30),
    price_delta      INTEGER NOT NULL DEFAULT 0 CHECK (price_delta BETWEEN 0 AND 1000000),
    is_default       INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    is_available     INTEGER NOT NULL DEFAULT 1 CHECK (is_available IN (0, 1)),
    sort_order       INTEGER NOT NULL DEFAULT 0,
    archived_at      INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (group_id, outlet_id) REFERENCES option_groups (id, outlet_id)
) STRICT;
CREATE INDEX options_group ON options (group_id, sort_order);
CREATE UNIQUE INDEX options_live_name ON options (group_id, name) WHERE archived_at IS NULL;

CREATE TABLE menu_item_option_groups (
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    menu_item_id     TEXT    NOT NULL,
    option_group_id  TEXT    NOT NULL,
    sort_order       INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (menu_item_id, option_group_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (menu_item_id, outlet_id) REFERENCES menu_items (id, outlet_id) ON DELETE CASCADE,
    FOREIGN KEY (option_group_id, outlet_id) REFERENCES option_groups (id, outlet_id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE INDEX menu_item_option_groups_group ON menu_item_option_groups (option_group_id);

CREATE TABLE staff (
    id                   TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id      TEXT    NOT NULL,
    outlet_id            TEXT    NOT NULL,
    display_name         TEXT    NOT NULL CHECK (length(display_name) BETWEEN 1 AND 40),
    staff_code           TEXT    NOT NULL CHECK (length(staff_code) BETWEEN 3 AND 12 AND staff_code NOT GLOB '*[^A-Z0-9]*'),
    role                 TEXT    NOT NULL CHECK (role IN ('owner', 'manager', 'cashier', 'kitchen')),
    pin_hash             TEXT    NOT NULL CHECK (pin_hash GLOB '$argon2id$*'),
    -- rolling 24 h ceiling of 20 failures from unknown devices (06 SEC-39); per-client lockout is login_guard
    unknown_failures               INTEGER NOT NULL DEFAULT 0 CHECK (unknown_failures BETWEEN 0 AND 20),
    unknown_failures_window_start  INTEGER,
    pin_changed_at       INTEGER NOT NULL,
    is_active            INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    last_login_at        INTEGER,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id)
) STRICT;
CREATE UNIQUE INDEX staff_active_name ON staff (outlet_id, display_name) WHERE is_active = 1;
CREATE UNIQUE INDEX staff_code_per_outlet ON staff (outlet_id, staff_code);

CREATE TABLE staff_sessions (
    token_hash           TEXT    NOT NULL PRIMARY KEY CHECK (length(token_hash) = 64),
    organization_id      TEXT    NOT NULL,
    outlet_id            TEXT    NOT NULL,
    staff_id             TEXT    NOT NULL,
    csrf_token           TEXT    NOT NULL CHECK (length(csrf_token) = 43),
    created_at           INTEGER NOT NULL,
    last_seen_at         INTEGER NOT NULL,  -- idle lock after 15 min for money and admin roles
    absolute_expires_at  INTEGER NOT NULL,
    revoked_at           INTEGER,
    user_agent           TEXT    CHECK (user_agent IS NULL OR length(user_agent) <= 200),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (staff_id, outlet_id) REFERENCES staff (id, outlet_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX staff_sessions_staff ON staff_sessions (staff_id);
CREATE INDEX staff_sessions_expiry ON staff_sessions (absolute_expires_at);

-- per (staff, client) lockout, reserved before argon2 runs (06 SEC-39). client_key is the SHA-256 of the
-- known-device token or of the client IP; rows are deleted 24 h after their last update (06 SEC-82).
CREATE TABLE login_guard (
    staff_id         TEXT    NOT NULL,
    client_key       TEXT    NOT NULL CHECK (length(client_key) = 64),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    failures         INTEGER NOT NULL DEFAULT 0 CHECK (failures BETWEEN 0 AND 3),
    locked_until     INTEGER,
    updated_at       INTEGER NOT NULL,
    PRIMARY KEY (staff_id, client_key),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (staff_id, outlet_id) REFERENCES staff (id, outlet_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX login_guard_updated ON login_guard (updated_at);

-- a successful login sets __Host-pm_kd bound to that staff member for 180 days (06 SEC-39): such a device
-- is exempt from the 24 h unknown-device ceiling, never from the 3-failures-per-5-minutes rule
CREATE TABLE known_devices (
    token_hash       TEXT    NOT NULL PRIMARY KEY CHECK (length(token_hash) = 64),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    staff_id         TEXT    NOT NULL,
    created_at       INTEGER NOT NULL,
    last_seen_at     INTEGER NOT NULL,
    expires_at       INTEGER NOT NULL,
    revoked_at       INTEGER,
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (staff_id, outlet_id) REFERENCES staff (id, outlet_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX known_devices_staff ON known_devices (staff_id);

CREATE TABLE orders (
    id                          TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id             TEXT    NOT NULL,
    outlet_id                   TEXT    NOT NULL,
    public_token                TEXT    NOT NULL UNIQUE CHECK (length(public_token) = 22),
    channel                     TEXT    NOT NULL CHECK (channel IN ('qr_table', 'qr_counter', 'cashier')),
    service_mode                TEXT    NOT NULL CHECK (service_mode IN ('dine_in', 'takeaway')),
    table_id                    TEXT,
    table_label                 TEXT    CHECK (table_label IS NULL OR length(table_label) BETWEEN 1 AND 20),
    table_source                TEXT    CHECK (table_source IS NULL OR table_source IN ('qr', 'manual')),
    -- optional nickname, 1..20 chars after normalization (BUILD_SPEC 3.8); purged after 30 days
    nickname                    TEXT    CHECK (nickname IS NULL OR length(nickname) BETWEEN 1 AND 20),
    -- SHA-256 of the customer device cookie pm_dev, for order-spam limits only (06 SEC-14/15); purged at 30 days
    device_hash                 TEXT    CHECK (device_hash IS NULL OR length(device_hash) = 64),
    status                      TEXT    NOT NULL DEFAULT 'pending_payment'
                                        CHECK (status IN ('pending_payment', 'queued', 'preparing', 'ready',
                                                          'completed', 'cancelled', 'voided')),
    payment_status              TEXT    NOT NULL DEFAULT 'unpaid'
                                        CHECK (payment_status IN ('unpaid', 'pending', 'paid', 'expired',
                                                                  'failed', 'refunded')),
    payment_method              TEXT    NOT NULL CHECK (payment_method IN ('qris', 'cash')),
    subtotal                    INTEGER NOT NULL CHECK (subtotal >= 0),
    tax_rate_bp                 INTEGER NOT NULL DEFAULT 0 CHECK (tax_rate_bp BETWEEN 0 AND 2500),
    tax_amount                  INTEGER NOT NULL DEFAULT 0 CHECK (tax_amount >= 0),
    service_rate_bp             INTEGER NOT NULL DEFAULT 0 CHECK (service_rate_bp BETWEEN 0 AND 2500),
    service_amount              INTEGER NOT NULL DEFAULT 0 CHECK (service_amount >= 0),
    total                       INTEGER NOT NULL CHECK (total BETWEEN 0 AND 10000000),
    -- total quantity of portions (06 SEC-08 caps it at 100; customers are capped at 50 in the service)
    item_count                  INTEGER NOT NULL CHECK (item_count BETWEEN 1 AND 100),
    bill_code                   TEXT    CHECK (bill_code IS NULL OR (length(bill_code) = 6
                                               AND bill_code NOT GLOB '*[^23456789ABCDEFGHJKMNPQRSTUVWXYZ]*')),
    payment_expires_at          INTEGER,
    extensions_used             INTEGER NOT NULL DEFAULT 0 CHECK (extensions_used BETWEEN 0 AND 10),
    queue_no                    INTEGER CHECK (queue_no IS NULL OR queue_no >= 1),
    queue_code                  TEXT    CHECK (queue_code IS NULL OR queue_code GLOB '[A-Z]-[0-9][0-9][0-9]*'),
    business_date               TEXT    NOT NULL
                                        CHECK (business_date GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
    cash_received               INTEGER,
    change_due                  INTEGER CHECK (change_due IS NULL OR change_due >= 0),
    cancel_reason               TEXT    CHECK (cancel_reason IS NULL OR cancel_reason IN ('customer', 'cashier', 'expired')),
    void_reason                 TEXT    CHECK (void_reason IS NULL OR length(void_reason) BETWEEN 3 AND 200),
    created_by_staff_id         TEXT,
    paid_confirmed_by_staff_id  TEXT,
    voided_by_staff_id          TEXT,
    cancelled_by_staff_id       TEXT,
    replaced_by_order_id        TEXT,
    -- bumped by trigger on every update; clients drop snapshots or events older than what they hold
    version                     INTEGER NOT NULL DEFAULT 1 CHECK (version >= 1),
    created_at                  INTEGER NOT NULL,
    updated_at                  INTEGER NOT NULL,
    paid_at                     INTEGER,
    preparing_at                INTEGER,
    ready_at                    INTEGER,
    completed_at                INTEGER,
    cancelled_at                INTEGER,
    voided_at                   INTEGER,
    last_called_at              INTEGER,
    pii_purged_at               INTEGER,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (table_id, outlet_id) REFERENCES dining_tables (id, outlet_id),
    FOREIGN KEY (created_by_staff_id, outlet_id) REFERENCES staff (id, outlet_id),
    FOREIGN KEY (paid_confirmed_by_staff_id, outlet_id) REFERENCES staff (id, outlet_id),
    FOREIGN KEY (voided_by_staff_id, outlet_id) REFERENCES staff (id, outlet_id),
    FOREIGN KEY (cancelled_by_staff_id, outlet_id) REFERENCES staff (id, outlet_id),
    FOREIGN KEY (replaced_by_order_id, outlet_id) REFERENCES orders (id, outlet_id),
    -- honest totals: nothing hidden between subtotal and total (QRIS surcharge is always Rp0)
    CHECK (total = subtotal + tax_amount + service_amount),
    CHECK ((channel = 'qr_table') = (table_id IS NOT NULL)),
    CHECK ((table_id IS NULL) = (table_source IS NULL)),
    CHECK (channel <> 'cashier' OR created_by_staff_id IS NOT NULL),
    CHECK (extensions_used = 0 OR payment_method = 'cash'),
    CHECK (replaced_by_order_id IS NULL OR status = 'cancelled'),
    CHECK (bill_code IS NULL OR (payment_method = 'cash' AND channel <> 'cashier')),
    CHECK ((queue_no IS NULL) = (queue_code IS NULL)),
    CHECK (queue_no IS NULL OR payment_status IN ('paid', 'refunded')),
    CHECK (cash_received IS NULL OR (payment_method = 'cash' AND cash_received >= total)),
    -- order status and payment status are separate fields, but tied by the prepaid invariant
    CHECK (
        (status = 'pending_payment' AND payment_status IN ('unpaid', 'pending', 'expired', 'failed'))
        OR (status IN ('queued', 'preparing', 'ready', 'completed') AND payment_status = 'paid'
            AND paid_at IS NOT NULL AND queue_no IS NOT NULL)
        OR (status = 'cancelled' AND payment_status IN ('unpaid', 'expired', 'failed')
            AND cancel_reason IS NOT NULL AND cancelled_at IS NOT NULL)
        OR (status = 'voided' AND payment_status IN ('paid', 'refunded')
            AND void_reason IS NOT NULL AND voided_at IS NOT NULL AND voided_by_staff_id IS NOT NULL)
    )
) STRICT;
CREATE INDEX orders_board ON orders (outlet_id, status, paid_at);
CREATE INDEX orders_business_date ON orders (outlet_id, business_date, status);
CREATE INDEX orders_pending_expiry ON orders (status, payment_expires_at);
CREATE INDEX orders_pii_purge ON orders (pii_purged_at, created_at);
CREATE INDEX orders_table ON orders (table_id);
CREATE INDEX orders_replaced_by ON orders (replaced_by_order_id);
CREATE INDEX orders_device_unpaid ON orders (device_hash, status);
-- a bill code is unique only among the outlet's still-unpaid orders, so codes are reusable later
CREATE UNIQUE INDEX orders_active_bill_code ON orders (outlet_id, bill_code)
    WHERE bill_code IS NOT NULL AND status = 'pending_payment';
CREATE UNIQUE INDEX orders_queue_no ON orders (outlet_id, business_date, queue_no) WHERE queue_no IS NOT NULL;

CREATE TABLE order_items (
    id               TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    order_id         TEXT    NOT NULL,
    menu_item_id     TEXT,
    name             TEXT    NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    unit_price       INTEGER NOT NULL CHECK (unit_price >= 0),
    options_price    INTEGER NOT NULL DEFAULT 0 CHECK (options_price >= 0),
    quantity         INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 50),
    line_total       INTEGER NOT NULL,
    -- kitchen note, single line, 1..120 chars after normalization; purged after 30 days
    note             TEXT    CHECK (note IS NULL OR length(note) BETWEEN 1 AND 120),
    sort_order       INTEGER NOT NULL,
    UNIQUE (id, outlet_id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (order_id, outlet_id) REFERENCES orders (id, outlet_id),
    FOREIGN KEY (menu_item_id, outlet_id) REFERENCES menu_items (id, outlet_id),
    CHECK (line_total = (unit_price + options_price) * quantity)
) STRICT;
CREATE INDEX order_items_order ON order_items (order_id, sort_order);
CREATE INDEX order_items_menu_item ON order_items (menu_item_id);

CREATE TABLE order_item_options (
    id               TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    order_item_id    TEXT    NOT NULL,
    option_id        TEXT,
    group_name       TEXT    NOT NULL CHECK (length(group_name) BETWEEN 1 AND 30),
    option_name      TEXT    NOT NULL CHECK (length(option_name) BETWEEN 1 AND 30),
    price_delta      INTEGER NOT NULL CHECK (price_delta >= 0),
    sort_order       INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (order_item_id, outlet_id) REFERENCES order_items (id, outlet_id),
    FOREIGN KEY (option_id, outlet_id) REFERENCES options (id, outlet_id)
) STRICT;
CREATE INDEX order_item_options_item ON order_item_options (order_item_id, sort_order);

-- every order status change; id is the transition_id staff clients use for the 5 s undo.
-- announce_at holds public announcements (TV, customer phone) until the undo window passes.
CREATE TABLE order_status_events (
    id                  INTEGER PRIMARY KEY,
    organization_id     TEXT    NOT NULL,
    outlet_id           TEXT    NOT NULL,
    order_id            TEXT    NOT NULL,
    from_status         TEXT    NOT NULL,
    to_status           TEXT    NOT NULL,
    kind                TEXT    NOT NULL CHECK (kind IN ('paid', 'forward', 'undo', 'return', 'announce',
                                                         'cancelled', 'voided')),
    staff_id            TEXT,
    at                  INTEGER NOT NULL,
    announce_at         INTEGER NOT NULL,
    announced_at        INTEGER,  -- set when public audiences were told; NULL while held
    undone_at           INTEGER,
    undone_by_event_id  INTEGER REFERENCES order_status_events (id),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (order_id, outlet_id) REFERENCES orders (id, outlet_id),
    FOREIGN KEY (staff_id, outlet_id) REFERENCES staff (id, outlet_id),
    CHECK (announce_at >= at)
) STRICT;
CREATE INDEX order_status_events_order ON order_status_events (order_id, id);
CREATE INDEX order_status_events_outlet_at ON order_status_events (outlet_id, at);
CREATE INDEX order_status_events_held ON order_status_events (announced_at, announce_at);

CREATE TABLE payments (
    id                       TEXT    NOT NULL PRIMARY KEY CHECK (length(id) = 36),
    organization_id          TEXT    NOT NULL,
    outlet_id                TEXT    NOT NULL,
    order_id                 TEXT    NOT NULL,
    method                   TEXT    NOT NULL CHECK (method IN ('qris', 'cash')),
    provider                 TEXT    NOT NULL CHECK (provider IN ('simulator', 'midtrans', 'cash')),
    -- gateway order_id: "PM-" + 12 RFC 4648 base32 chars from the OS RNG (06 SEC-20); NULL for cash
    provider_ref             TEXT    UNIQUE CHECK (provider_ref IS NULL OR (length(provider_ref) = 15
                                               AND substr(provider_ref, 1, 3) = 'PM-'
                                               AND substr(provider_ref, 4) NOT GLOB '*[^A-Z2-7]*')),
    provider_transaction_id  TEXT    CHECK (provider_transaction_id IS NULL OR length(provider_transaction_id) <= 64),
    status                   TEXT    NOT NULL
                                     CHECK (status IN ('creating', 'pending', 'paid', 'expired', 'failed',
                                                       'cancelled', 'refunded', 'paid_unapplied')),
    amount                   INTEGER NOT NULL CHECK (amount >= 0),
    qr_string                TEXT    CHECK (qr_string IS NULL OR length(qr_string) <= 1024),
    qr_image_url             TEXT    CHECK (qr_image_url IS NULL OR length(qr_image_url) <= 512),
    gateway_status           TEXT    CHECK (gateway_status IS NULL OR length(gateway_status) <= 40),
    expires_at               INTEGER,
    paid_at                  INTEGER,
    refunded_at              INTEGER,
    refund_method            TEXT    CHECK (refund_method IS NULL OR refund_method IN ('cash_returned', 'gateway_dashboard')),
    refunded_by_staff_id     TEXT,
    cash_received            INTEGER,
    change_due               INTEGER CHECK (change_due IS NULL OR change_due >= 0),
    confirmed_by_staff_id    TEXT,
    created_at               INTEGER NOT NULL,
    updated_at               INTEGER NOT NULL,
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id),
    FOREIGN KEY (order_id, outlet_id) REFERENCES orders (id, outlet_id),
    FOREIGN KEY (confirmed_by_staff_id, outlet_id) REFERENCES staff (id, outlet_id),
    FOREIGN KEY (refunded_by_staff_id, outlet_id) REFERENCES staff (id, outlet_id),
    CHECK ((method = 'cash') = (provider = 'cash')),
    CHECK ((provider = 'cash') = (provider_ref IS NULL)),
    CHECK (status NOT IN ('paid', 'paid_unapplied', 'refunded') OR paid_at IS NOT NULL),
    CHECK (status <> 'refunded' OR (refunded_at IS NOT NULL AND refund_method IS NOT NULL
                                    AND refunded_by_staff_id IS NOT NULL)),
    CHECK (method = 'qris' OR (status IN ('paid', 'refunded') AND cash_received >= amount
                               AND confirmed_by_staff_id IS NOT NULL))
) STRICT;
CREATE INDEX payments_order ON payments (order_id);
CREATE INDEX payments_outlet_paid ON payments (outlet_id, paid_at);
CREATE INDEX payments_open_expiry ON payments (status, expires_at);
-- at most one live QRIS charge and at most one applied payment per order (double-charge guard)
CREATE UNIQUE INDEX payments_one_open_per_order ON payments (order_id) WHERE status IN ('creating', 'pending');
CREATE UNIQUE INDEX payments_one_paid_per_order ON payments (order_id) WHERE status = 'paid';

CREATE TABLE payment_events (
    id                       INTEGER PRIMARY KEY,
    organization_id          TEXT    NOT NULL,
    outlet_id                TEXT    NOT NULL,
    provider                 TEXT    NOT NULL CHECK (provider IN ('midtrans', 'simulator')),
    provider_ref             TEXT    NOT NULL,
    provider_transaction_id  TEXT    NOT NULL,
    transaction_status       TEXT    NOT NULL CHECK (length(transaction_status) BETWEEN 1 AND 40),
    status_code              TEXT    NOT NULL CHECK (length(status_code) BETWEEN 1 AND 8),
    gross_amount             TEXT    NOT NULL CHECK (length(gross_amount) BETWEEN 1 AND 24),
    fraud_status             TEXT,
    raw_body                 TEXT    NOT NULL CHECK (length(raw_body) <= 16384),
    received_at              INTEGER NOT NULL,
    processed_at             INTEGER,
    outcome                  TEXT    CHECK (outcome IS NULL OR outcome IN ('applied', 'no_change', 'stale',
                                                'amount_mismatch', 'paid_unapplied', 'unknown_payment')),
    attempts                 INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    -- only signature-verified notifications are stored; duplicates of the same status are dropped
    UNIQUE (provider, provider_transaction_id, transaction_status),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id)
) STRICT;
CREATE INDEX payment_events_unprocessed ON payment_events (processed_at, id);

CREATE TABLE idempotency_keys (
    scope            TEXT    NOT NULL CHECK (length(scope) BETWEEN 3 AND 120),
    key              TEXT    NOT NULL CHECK (length(key) BETWEEN 16 AND 64),
    request_hash     TEXT    NOT NULL CHECK (length(request_hash) = 64),
    state            TEXT    NOT NULL CHECK (state IN ('in_progress', 'completed')),
    response_status  INTEGER CHECK (response_status IS NULL OR response_status BETWEEN 200 AND 599),
    -- replays of resource-creating calls re-render the resource's current state from resource_id
    resource_id      TEXT,
    response_body    TEXT    CHECK (response_body IS NULL OR length(response_body) <= 65536),
    created_at       INTEGER NOT NULL,
    expires_at       INTEGER NOT NULL,
    PRIMARY KEY (scope, key),
    CHECK ((state = 'completed') = (response_status IS NOT NULL)),
    CHECK (state = 'in_progress' OR resource_id IS NOT NULL OR response_body IS NOT NULL)
) STRICT, WITHOUT ROWID;
CREATE INDEX idempotency_keys_expiry ON idempotency_keys (expires_at);

-- daily queue numbers per outlet, shared by every channel; bumped with one UPSERT ... RETURNING
CREATE TABLE queue_counters (
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT    NOT NULL,
    business_date    TEXT    NOT NULL CHECK (business_date GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'),
    last_no          INTEGER NOT NULL CHECK (last_no >= 1),
    PRIMARY KEY (outlet_id, business_date),
    FOREIGN KEY (outlet_id, organization_id) REFERENCES outlets (id, organization_id)
) STRICT, WITHOUT ROWID;

-- append-only and hash-chained (06 SEC-78): hash = SHA-256(prev_hash || canonical row); never personal data
CREATE TABLE audit_log (
    id               INTEGER PRIMARY KEY,
    organization_id  TEXT    NOT NULL,
    outlet_id        TEXT,
    at_ms            INTEGER NOT NULL,
    actor_kind       TEXT    NOT NULL CHECK (actor_kind IN ('staff', 'customer', 'system', 'gateway')),
    actor_staff_id   TEXT,
    action           TEXT    NOT NULL CHECK (length(action) BETWEEN 3 AND 60),
    target_type      TEXT    NOT NULL CHECK (length(target_type) BETWEEN 2 AND 40),
    target_id        TEXT,
    before_json      TEXT    CHECK (before_json IS NULL OR (json_valid(before_json) AND length(before_json) <= 4096)),
    after_json       TEXT    CHECK (after_json IS NULL OR (json_valid(after_json) AND length(after_json) <= 4096)),
    reason           TEXT    CHECK (reason IS NULL OR length(reason) <= 200),
    request_id       TEXT,
    prev_hash        TEXT    CHECK (prev_hash IS NULL OR length(prev_hash) = 64),
    hash             TEXT    NOT NULL UNIQUE CHECK (length(hash) = 64),
    FOREIGN KEY (organization_id) REFERENCES organizations (id)
) STRICT;
CREATE INDEX audit_log_outlet_at ON audit_log (outlet_id, at_ms);
CREATE INDEX audit_log_target ON audit_log (target_type, target_id);

-- append-only audit log
CREATE TRIGGER audit_log_no_update BEFORE UPDATE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log is append-only');
END;
CREATE TRIGGER audit_log_no_delete BEFORE DELETE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log is append-only');
END;

-- verified gateway notifications are evidence: only processing bookkeeping may change
CREATE TRIGGER payment_events_immutable
BEFORE UPDATE OF organization_id, outlet_id, provider, provider_ref, provider_transaction_id,
                 transaction_status, status_code, gross_amount, fraud_status, raw_body, received_at
ON payment_events
BEGIN
    SELECT RAISE(ABORT, 'payment_events is append-only');
END;
CREATE TRIGGER payment_events_no_delete BEFORE DELETE ON payment_events
BEGIN
    SELECT RAISE(ABORT, 'payment_events is append-only');
END;

-- money never changes after an order is created; orders and payments are never deleted
CREATE TRIGGER orders_amounts_immutable
BEFORE UPDATE OF subtotal, tax_rate_bp, tax_amount, service_rate_bp, service_amount, total, item_count,
                 organization_id, outlet_id, public_token, channel
ON orders
BEGIN
    SELECT RAISE(ABORT, 'order amounts and identity are immutable');
END;
CREATE TRIGGER orders_terminal_status BEFORE UPDATE OF status ON orders
WHEN OLD.status IN ('cancelled', 'voided') AND NEW.status <> OLD.status
BEGIN
    SELECT RAISE(ABORT, 'order is in a terminal state');
END;
CREATE TRIGGER orders_bump_version AFTER UPDATE ON orders
WHEN NEW.version = OLD.version
BEGIN
    UPDATE orders SET version = OLD.version + 1 WHERE id = OLD.id;
END;
CREATE TRIGGER orders_no_delete BEFORE DELETE ON orders
BEGIN
    SELECT RAISE(ABORT, 'orders are never deleted');
END;
CREATE TRIGGER order_items_immutable
BEFORE UPDATE OF order_id, menu_item_id, name, unit_price, options_price, quantity, line_total
ON order_items
BEGIN
    SELECT RAISE(ABORT, 'order items are immutable');
END;
CREATE TRIGGER order_items_no_delete BEFORE DELETE ON order_items
BEGIN
    SELECT RAISE(ABORT, 'order items are never deleted');
END;
CREATE TRIGGER payments_amount_immutable
BEFORE UPDATE OF amount, order_id, method, provider, provider_ref ON payments
BEGIN
    SELECT RAISE(ABORT, 'payment amount and identity are immutable');
END;
CREATE TRIGGER payments_paid_only_to_refunded BEFORE UPDATE OF status ON payments
WHEN OLD.status = 'paid' AND NEW.status NOT IN ('paid', 'refunded')
BEGIN
    SELECT RAISE(ABORT, 'a paid payment can only become refunded');
END;
CREATE TRIGGER payments_unapplied_only_to_refunded BEFORE UPDATE OF status ON payments
WHEN OLD.status = 'paid_unapplied' AND NEW.status NOT IN ('paid_unapplied', 'refunded')
BEGIN
    SELECT RAISE(ABORT, 'an unapplied payment can only become refunded');
END;
CREATE TRIGGER payments_refunded_final BEFORE UPDATE OF status ON payments
WHEN OLD.status = 'refunded' AND NEW.status <> 'refunded'
BEGIN
    SELECT RAISE(ABORT, 'a refunded payment is final');
END;
CREATE TRIGGER payments_no_delete BEFORE DELETE ON payments
BEGIN
    SELECT RAISE(ABORT, 'payments are never deleted');
END;
CREATE TRIGGER order_status_events_immutable
BEFORE UPDATE OF organization_id, outlet_id, order_id, from_status, to_status, kind, staff_id, at, announce_at
ON order_status_events
BEGIN
    SELECT RAISE(ABORT, 'order_status_events is append-only');
END;
CREATE TRIGGER order_status_events_no_delete BEFORE DELETE ON order_status_events
BEGIN
    SELECT RAISE(ABORT, 'order_status_events is append-only');
END;
