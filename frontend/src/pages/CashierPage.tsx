import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';
import {
  Banknote,
  CheckCircle2,
  Minus,
  Plus,
  Printer,
  QrCode,
  Receipt,
  Search,
  ShoppingBag,
  Trash2,
  X,
} from 'lucide-react';
import { AppShell } from '../components/AppShell';
import { useAuth } from '../context/AuthContext';
import { api, subscribeEvents } from '../lib/api';
import { formatRupiah, formatTimeWib } from '../lib/format';
import type { Category, ConfirmCashResponse, MenuItemView, OrderView } from '../types/pos';

interface CounterCartItem {
  item: MenuItemView;
  quantity: number;
}

export function CashierPage() {
  const { outlet } = useAuth();
  const [tab, setTab] = useState<'bills' | 'counter'>('bills');
  const [connected, setConnected] = useState(true);

  const [bills, setBills] = useState<OrderView[]>([]);
  const [selectedBill, setSelectedBill] = useState<OrderView | null>(null);
  const [billSearch, setBillSearch] = useState('');
  const [cashReceivedStr, setCashReceivedStr] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [receiptModal, setReceiptModal] = useState<ConfirmCashResponse | null>(null);

  const [categories, setCategories] = useState<Category[]>([]);
  const [menuItems, setMenuItems] = useState<MenuItemView[]>([]);
  const [activeCat, setActiveCat] = useState<string>('ALL');
  const [menuSearch, setMenuSearch] = useState('');
  const [counterCart, setCounterCart] = useState<CounterCartItem[]>([]);
  const [counterName, setCounterName] = useState('');
  const [counterPay, setCounterPay] = useState<'cash' | 'qris'>('cash');
  const [counterCashStr, setCounterCashStr] = useState('');

  const loadBills = useCallback(async () => {
    try {
      const list = await api.getPendingBills();
      setBills(list);
      setSelectedBill((prev) => {
        if (!prev) return list[0] || null;
        return list.find((b) => b.id === prev.id) || list[0] || null;
      });
    } catch {
      // retry on next poll
    }
  }, []);

  const loadCatalog = useCallback(async () => {
    try {
      const res = await api.getCounterMenu(outlet?.slug || 'demo');
      setCategories(res.categories);
      setMenuItems(res.menu_items);
    } catch {
      // retry
    }
  }, [outlet?.slug]);

  useEffect(() => {
    void loadBills();
    void loadCatalog();
    const unsub = subscribeEvents(
      (ev) => {
        if (ev.kind.startsWith('order.') || ev.kind === 'resync') void loadBills();
        if (ev.kind === 'menu.updated') void loadCatalog();
      },
      (ok) => setConnected(ok)
    );
    const timer = setInterval(() => void loadBills(), 10_000);
    return () => {
      unsub();
      clearInterval(timer);
    };
  }, [loadBills, loadCatalog]);

  useEffect(() => {
    if (selectedBill) {
      setCashReceivedStr(String(selectedBill.total_idr));
      setError(null);
    }
  }, [selectedBill?.id]);

  async function handleLookup(e: FormEvent) {
    e.preventDefault();
    const q = billSearch.trim();
    if (!q) return;
    setError(null);
    try {
      const found = await api.lookupBill(q);
      setSelectedBill(found);
      setCashReceivedStr(String(found.total_idr));
      setBillSearch('');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Kode tagihan tidak ditemukan.');
    }
  }

  async function handleConfirmCash() {
    if (!selectedBill) return;
    const received = Number(cashReceivedStr.replace(/\D/g, '')) || 0;
    if (received < selectedBill.total_idr) {
      setError('Uang diterima lebih kecil dari total tagihan.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const res = await api.confirmCash(selectedBill.id, received);
      setReceiptModal(res);
      await loadBills();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal mengonfirmasi pembayaran.');
    } finally {
      setBusy(false);
    }
  }

  const filteredMenu = useMemo(() => {
    const q = menuSearch.trim().toLowerCase();
    return menuItems.filter((m) => {
      if (activeCat !== 'ALL' && m.category_id !== activeCat) return false;
      if (q && !m.name.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [menuItems, activeCat, menuSearch]);

  const counterSubtotal = useMemo(
    () => counterCart.reduce((acc, c) => acc + c.item.price_idr * c.quantity, 0),
    [counterCart]
  );
  const counterService = outlet ? Math.round((counterSubtotal * outlet.service_bps) / 10000) : 0;
  const counterTax = outlet
    ? Math.round(((counterSubtotal + counterService) * outlet.tax_bps) / 10000)
    : 0;
  const counterTotal = counterSubtotal + counterService + counterTax;

  function addCounterItem(item: MenuItemView) {
    if (!item.is_available) return;
    setCounterCart((prev) => {
      const idx = prev.findIndex((c) => c.item.id === item.id);
      if (idx >= 0) {
        const next = [...prev];
        next[idx] = { ...next[idx], quantity: next[idx].quantity + 1 };
        return next;
      }
      return [...prev, { item, quantity: 1 }];
    });
  }

  function updateCounterQty(id: string, delta: number) {
    setCounterCart((prev) =>
      prev
        .map((c) => (c.item.id === id ? { ...c, quantity: c.quantity + delta } : c))
        .filter((c) => c.quantity > 0)
    );
  }

  async function submitCounterOrder() {
    if (counterCart.length === 0) return;
    const cashNum =
      counterPay === 'cash'
        ? Number(counterCashStr.replace(/\D/g, '')) || counterTotal
        : undefined;
    if (counterPay === 'cash' && (cashNum || 0) < counterTotal) {
      setError('Uang tunai kurang dari total pesanan.');
      return;
    }

    setBusy(true);
    setError(null);
    try {
      const res = await api.createCounterOrder({
        customer_nickname: counterName.trim(),
        payment_method: counterPay,
        cash_received_idr: cashNum,
        notes: '',
        items: counterCart.map((c) => ({
          menu_item_id: c.item.id,
          quantity: c.quantity,
          choice_ids: [],
          item_note: '',
        })),
      });
      setReceiptModal(res);
      setCounterCart([]);
      setCounterName('');
      setCounterCashStr('');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal membuat pesanan bungkus.');
    } finally {
      setBusy(false);
    }
  }

  const receivedNum = Number(cashReceivedStr.replace(/\D/g, '')) || 0;
  const changePreview = selectedBill ? Math.max(0, receivedNum - selectedBill.total_idr) : 0;

  return (
    <AppShell
      title="Kasir"
      subtitle="Konfirmasi tagihan tunai dan input pesanan bungkus"
      connected={connected}
      headerActions={
        <div className="inline-flex p-1 rounded-lg bg-[var(--bg-subtle)]">
          <button
            type="button"
            onClick={() => {
              setTab('bills');
              setError(null);
            }}
            className={`px-3 h-7 rounded-md text-xs font-medium transition-colors ${
              tab === 'bills'
                ? 'bg-white text-[var(--ink-primary)] shadow-[var(--shadow-sm)]'
                : 'text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]'
            }`}
          >
            Tagihan tunai ({bills.length})
          </button>
          <button
            type="button"
            onClick={() => {
              setTab('counter');
              setError(null);
            }}
            className={`px-3 h-7 rounded-md text-xs font-medium transition-colors ${
              tab === 'counter'
                ? 'bg-white text-[var(--ink-primary)] shadow-[var(--shadow-sm)]'
                : 'text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]'
            }`}
          >
            Pesanan bungkus
          </button>
        </div>
      }
    >
      {error && (
        <div className="mb-4 rounded-xl bg-[var(--status-red-bg)] border border-[var(--status-red-border)] px-4 py-3 text-xs text-[var(--status-red-ink)] flex items-center justify-between">
          <span>{error}</span>
          <button type="button" onClick={() => setError(null)} aria-label="Tutup pesan">
            <X className="w-4 h-4" />
          </button>
        </div>
      )}

      {tab === 'bills' ? (
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-5">
          <div className="lg:col-span-5 space-y-4">
            <form
              onSubmit={handleLookup}
              className="bg-white rounded-xl border border-[var(--border-hairline)] p-4"
            >
              <label
                htmlFor="cashier-bill-search"
                className="block text-xs font-medium text-[var(--ink-secondary)] mb-2"
              >
                Cari kode tagihan
              </label>
              <div className="flex gap-2">
                <div className="relative flex-1">
                  <Search
                    className="w-4 h-4 text-[var(--ink-muted)] absolute left-3 top-1/2 -translate-y-1/2"
                    strokeWidth={1.6}
                  />
                  <input
                    id="cashier-bill-search"
                    type="text"
                    value={billSearch}
                    onChange={(e) => setBillSearch(e.target.value.toUpperCase())}
                    placeholder="ABC-123"
                    className="w-full h-10 pl-9 pr-3 rounded-lg border border-[var(--border-strong)] text-sm font-mono-num uppercase focus:border-[var(--brand)] focus:outline-none"
                  />
                </div>
                <button
                  type="submit"
                  className="px-4 h-10 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium transition-colors"
                >
                  Cari
                </button>
              </div>
            </form>

            <div className="bg-white rounded-xl border border-[var(--border-hairline)] overflow-hidden">
              <div className="px-4 py-3 border-b border-[var(--border-hairline)] flex items-center justify-between">
                <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
                  Menunggu pembayaran tunai
                </h2>
                <span className="font-mono-num text-xs text-[var(--ink-muted)]">{bills.length}</span>
              </div>

              {bills.length === 0 ? (
                <div className="p-8 text-center text-xs text-[var(--ink-muted)] leading-relaxed">
                  Belum ada tagihan tunai yang menunggu. Pesanan baru dari meja otomatis tampil di
                  sini.
                </div>
              ) : (
                <div className="divide-y divide-[var(--border-hairline)] max-h-[520px] overflow-y-auto">
                  {bills.map((bill) => {
                    const active = selectedBill?.id === bill.id;
                    return (
                      <button
                        key={bill.id}
                        type="button"
                        onClick={() => setSelectedBill(bill)}
                        className={`w-full px-4 py-3.5 text-left flex items-center justify-between gap-3 transition-colors ${
                          active ? 'bg-[var(--brand-soft)]' : 'hover:bg-[var(--bg-page)]'
                        }`}
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="font-mono-num text-sm font-semibold text-[var(--ink-primary)]">
                              {bill.bill_code}
                            </span>
                            <span className="text-xs text-[var(--ink-secondary)]">
                              {bill.table_label || 'Bungkus'}
                            </span>
                          </div>
                          <div className="text-xs text-[var(--ink-muted)] mt-0.5 truncate">
                            {bill.customer_nickname ? `${bill.customer_nickname}, ` : ''}
                            {bill.items.reduce((s, i) => s + i.quantity, 0)} item ·{' '}
                            {formatTimeWib(bill.created_at)}
                          </div>
                        </div>
                        <span className="text-sm font-semibold text-[var(--ink-primary)] tabular-nums shrink-0">
                          {formatRupiah(bill.total_idr)}
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          </div>

          <div className="lg:col-span-7">
            {!selectedBill ? (
              <div className="bg-white rounded-xl border border-[var(--border-hairline)] p-12 text-center">
                <Receipt
                  className="w-8 h-8 text-[var(--ink-muted)] mx-auto mb-3"
                  strokeWidth={1.5}
                />
                <h3 className="text-sm font-semibold text-[var(--ink-primary)]">
                  Pilih tagihan di sebelah kiri
                </h3>
                <p className="text-xs text-[var(--ink-muted)] mt-1">
                  Atau masukkan 6 karakter kode tagihan pelanggan untuk menerima tunai.
                </p>
              </div>
            ) : (
              <div className="bg-white rounded-xl border border-[var(--border-hairline)] overflow-hidden">
                <div className="px-6 py-4 border-b border-[var(--border-hairline)] flex items-center justify-between">
                  <div>
                    <div className="text-xs text-[var(--ink-muted)]">Kode tagihan</div>
                    <div className="font-mono-num text-2xl font-semibold text-[var(--ink-primary)]">
                      {selectedBill.bill_code}
                    </div>
                  </div>
                  <div className="text-right">
                    <span className="inline-flex px-2.5 py-1 rounded-lg bg-[var(--bg-subtle)] text-xs font-medium text-[var(--ink-primary)]">
                      {selectedBill.table_label || 'Pesanan bungkus'}
                    </span>
                    {selectedBill.customer_nickname && (
                      <div className="text-xs text-[var(--ink-muted)] mt-1">
                        a.n. {selectedBill.customer_nickname}
                      </div>
                    )}
                  </div>
                </div>

                <div className="p-6 space-y-5">
                  <div className="space-y-2.5">
                    {selectedBill.items.map((it) => (
                      <div key={it.id} className="flex items-start justify-between text-sm">
                        <div>
                          <span className="font-medium text-[var(--ink-primary)]">
                            <span className="font-mono-num text-[var(--ink-secondary)] mr-1.5">
                              {it.quantity}x
                            </span>
                            {it.item_name}
                          </span>
                          {Array.isArray(it.selected_options) && it.selected_options.length > 0 && (
                            <div className="text-xs text-[var(--ink-muted)]">
                              {it.selected_options.map((o) => o.name).join(', ')}
                            </div>
                          )}
                          {it.item_note && (
                            <div className="text-xs text-[var(--status-amber-ink)]">
                              Catatan: {it.item_note}
                            </div>
                          )}
                        </div>
                        <span className="font-medium text-[var(--ink-primary)] tabular-nums">
                          {formatRupiah(it.line_total_idr)}
                        </span>
                      </div>
                    ))}
                  </div>

                  <div className="pt-4 receipt-divider space-y-1.5 text-xs">
                    <div className="flex justify-between text-[var(--ink-secondary)]">
                      <span>Subtotal</span>
                      <span className="tabular-nums">{formatRupiah(selectedBill.subtotal_idr)}</span>
                    </div>
                    {selectedBill.service_idr > 0 && (
                      <div className="flex justify-between text-[var(--ink-secondary)]">
                        <span>Biaya layanan</span>
                        <span className="tabular-nums">{formatRupiah(selectedBill.service_idr)}</span>
                      </div>
                    )}
                    {selectedBill.tax_idr > 0 && (
                      <div className="flex justify-between text-[var(--ink-secondary)]">
                        <span>Pajak</span>
                        <span className="tabular-nums">{formatRupiah(selectedBill.tax_idr)}</span>
                      </div>
                    )}
                    <div className="flex justify-between pt-2 text-base font-semibold text-[var(--ink-primary)]">
                      <span>Total tagihan</span>
                      <span className="tabular-nums text-[var(--brand)]">
                        {formatRupiah(selectedBill.total_idr)}
                      </span>
                    </div>
                  </div>

                  {selectedBill.payment_status === 'unpaid' ? (
                    <div className="space-y-3 pt-2">
                      <label
                        htmlFor="cash-received"
                        className="block text-xs font-medium text-[var(--ink-secondary)]"
                      >
                        Uang tunai diterima (Rp)
                      </label>
                      <input
                        id="cash-received"
                        type="text"
                        inputMode="numeric"
                        value={cashReceivedStr}
                        onChange={(e) => setCashReceivedStr(e.target.value.replace(/\D/g, ''))}
                        className="w-full h-12 px-4 rounded-xl border border-[var(--border-strong)] font-mono-num text-lg font-semibold text-[var(--ink-primary)] focus:border-[var(--brand)] focus:outline-none"
                      />

                      <div className="flex flex-wrap gap-2">
                        {[
                          { label: 'Uang pas', val: selectedBill.total_idr },
                          { label: 'Rp20.000', val: 20_000 },
                          { label: 'Rp50.000', val: 50_000 },
                          { label: 'Rp100.000', val: 100_000 },
                        ].map((chip) => (
                          <button
                            key={chip.label}
                            type="button"
                            onClick={() => setCashReceivedStr(String(chip.val))}
                            className="px-3 h-8 rounded-lg border border-[var(--border-hairline)] bg-[var(--bg-page)] hover:bg-[var(--bg-hover)] text-xs font-medium text-[var(--ink-primary)] transition-colors"
                          >
                            {chip.label}
                          </button>
                        ))}
                      </div>

                      <div className="flex items-center justify-between rounded-xl bg-[var(--brand-soft)] border border-[var(--brand-border)] px-4 py-3">
                        <span className="text-xs font-medium text-[var(--brand)]">Kembalian</span>
                        <span className="font-mono-num text-lg font-semibold text-[var(--brand)]">
                          {formatRupiah(changePreview)}
                        </span>
                      </div>

                      <button
                        type="button"
                        disabled={busy || receivedNum < selectedBill.total_idr}
                        onClick={() => void handleConfirmCash()}
                        className="w-full h-12 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] disabled:opacity-50 text-white text-sm font-semibold inline-flex items-center justify-center gap-2 transition-colors active:scale-[0.98]"
                      >
                        <CheckCircle2 className="w-4 h-4" strokeWidth={1.75} />
                        {busy ? 'Memproses...' : 'Konfirmasi tunai & kirim ke dapur'}
                      </button>
                    </div>
                  ) : (
                    <div className="rounded-xl bg-[var(--status-green-bg)] border border-[var(--status-green-border)] px-4 py-3 text-xs font-medium text-[var(--status-green-ink)]">
                      Tagihan sudah lunas (Nomor antrean: {selectedBill.queue_code || '-'}).
                    </div>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-12 gap-5">
          <div className="lg:col-span-8 space-y-4">
            <div className="bg-white rounded-xl border border-[var(--border-hairline)] p-3 flex flex-wrap items-center gap-3">
              <div className="relative flex-1 min-w-[200px]">
                <Search
                  className="w-4 h-4 text-[var(--ink-muted)] absolute left-3 top-1/2 -translate-y-1/2"
                  strokeWidth={1.6}
                />
                <input
                  type="search"
                  value={menuSearch}
                  onChange={(e) => setMenuSearch(e.target.value)}
                  placeholder="Cari menu"
                  className="w-full h-9 pl-9 pr-3 rounded-lg border border-[var(--border-hairline)] text-sm focus:border-[var(--brand)] focus:outline-none"
                />
              </div>
              <div className="flex items-center gap-1.5 overflow-x-auto no-scrollbar">
                <button
                  type="button"
                  onClick={() => setActiveCat('ALL')}
                  className={`px-3 h-8 rounded-lg text-xs font-medium transition-colors ${
                    activeCat === 'ALL'
                      ? 'bg-[var(--brand)] text-white'
                      : 'bg-[var(--bg-subtle)] text-[var(--ink-secondary)]'
                  }`}
                >
                  Semua
                </button>
                {categories.map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => setActiveCat(c.id)}
                    className={`px-3 h-8 rounded-lg text-xs font-medium shrink-0 transition-colors ${
                      activeCat === c.id
                        ? 'bg-[var(--brand)] text-white'
                        : 'bg-[var(--bg-subtle)] text-[var(--ink-secondary)]'
                    }`}
                  >
                    {c.name}
                  </button>
                ))}
              </div>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-3 gap-3">
              {filteredMenu.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  disabled={!item.is_available}
                  onClick={() => addCounterItem(item)}
                  className={`bg-white rounded-xl border border-[var(--border-hairline)] p-3.5 text-left transition-colors flex flex-col justify-between min-h-[104px] ${
                    item.is_available
                      ? 'hover:border-[var(--brand)] active:scale-[0.98]'
                      : 'opacity-50'
                  }`}
                >
                  <div className="text-sm font-medium text-[var(--ink-primary)] line-clamp-2">
                    {item.name}
                  </div>
                  <div className="mt-3 flex items-center justify-between">
                    <span className="text-sm font-semibold text-[var(--brand)] tabular-nums">
                      {formatRupiah(item.price_idr)}
                    </span>
                    {!item.is_available && (
                      <span className="text-[11px] text-[var(--status-red-ink)]">Habis</span>
                    )}
                  </div>
                </button>
              ))}
            </div>
          </div>

          <div className="lg:col-span-4">
            <div className="bg-white rounded-xl border border-[var(--border-hairline)] p-5 sticky top-20 space-y-4">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2 text-sm font-semibold text-[var(--ink-primary)]">
                  <ShoppingBag className="w-4 h-4 text-[var(--ink-muted)]" strokeWidth={1.6} />
                  Pesanan bungkus
                </div>
                {counterCart.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setCounterCart([])}
                    className="text-xs text-[var(--status-red-ink)] hover:underline inline-flex items-center gap-1"
                  >
                    <Trash2 className="w-3.5 h-3.5" strokeWidth={1.6} />
                    Hapus
                  </button>
                )}
              </div>

              {counterCart.length === 0 ? (
                <div className="py-10 text-center text-xs text-[var(--ink-muted)]">
                  Ketuk menu di sebelah kiri untuk menambahkan pesanan.
                </div>
              ) : (
                <>
                  <div className="space-y-2.5 max-h-[260px] overflow-y-auto pr-1">
                    {counterCart.map((c) => (
                      <div key={c.item.id} className="flex items-center justify-between gap-2 text-xs">
                        <div className="min-w-0">
                          <div className="font-medium text-[var(--ink-primary)] truncate">
                            {c.item.name}
                          </div>
                          <div className="text-[var(--ink-muted)] tabular-nums">
                            {formatRupiah(c.item.price_idr * c.quantity)}
                          </div>
                        </div>
                        <div className="flex items-center gap-1 bg-[var(--bg-subtle)] rounded-lg p-0.5 shrink-0">
                          <button
                            type="button"
                            onClick={() => updateCounterQty(c.item.id, -1)}
                            aria-label={`Kurangi ${c.item.name}`}
                            className="w-6 h-6 rounded-md bg-white flex items-center justify-center"
                          >
                            <Minus className="w-3 h-3" />
                          </button>
                          <span className="w-5 text-center font-medium tabular-nums">
                            {c.quantity}
                          </span>
                          <button
                            type="button"
                            onClick={() => updateCounterQty(c.item.id, 1)}
                            aria-label={`Tambah ${c.item.name}`}
                            className="w-6 h-6 rounded-md bg-white flex items-center justify-center"
                          >
                            <Plus className="w-3 h-3" />
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>

                  <input
                    type="text"
                    value={counterName}
                    onChange={(e) => setCounterName(e.target.value)}
                    placeholder="Nama pelanggan (opsional)"
                    className="w-full h-9 px-3 rounded-lg border border-[var(--border-hairline)] text-xs focus:border-[var(--brand)] focus:outline-none"
                  />

                  <div className="grid grid-cols-2 gap-2">
                    <button
                      type="button"
                      onClick={() => setCounterPay('cash')}
                      className={`h-9 rounded-lg border text-xs font-medium inline-flex items-center justify-center gap-1.5 transition-colors ${
                        counterPay === 'cash'
                          ? 'border-[var(--brand)] bg-[var(--brand-soft)] text-[var(--brand)]'
                          : 'border-[var(--border-hairline)] text-[var(--ink-secondary)]'
                      }`}
                    >
                      <Banknote className="w-4 h-4" strokeWidth={1.6} />
                      Tunai
                    </button>
                    <button
                      type="button"
                      onClick={() => setCounterPay('qris')}
                      className={`h-9 rounded-lg border text-xs font-medium inline-flex items-center justify-center gap-1.5 transition-colors ${
                        counterPay === 'qris'
                          ? 'border-[var(--brand)] bg-[var(--brand-soft)] text-[var(--brand)]'
                          : 'border-[var(--border-hairline)] text-[var(--ink-secondary)]'
                      }`}
                    >
                      <QrCode className="w-4 h-4" strokeWidth={1.6} />
                      QRIS
                    </button>
                  </div>

                  {counterPay === 'cash' && (
                    <input
                      type="text"
                      inputMode="numeric"
                      value={counterCashStr}
                      onChange={(e) => setCounterCashStr(e.target.value.replace(/\D/g, ''))}
                      placeholder={`Uang diterima (kosong = ${formatRupiah(counterTotal)})`}
                      className="w-full h-9 px-3 rounded-lg border border-[var(--border-hairline)] text-xs tabular-nums focus:border-[var(--brand)] focus:outline-none"
                    />
                  )}

                  <div className="pt-3 receipt-divider flex justify-between items-center">
                    <span className="text-xs text-[var(--ink-secondary)]">Total</span>
                    <span className="text-base font-semibold text-[var(--brand)] tabular-nums">
                      {formatRupiah(counterTotal)}
                    </span>
                  </div>

                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void submitCounterOrder()}
                    className="w-full h-11 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-sm font-medium transition-colors active:scale-[0.98]"
                  >
                    {busy ? 'Memproses...' : 'Bayar & kirim ke dapur'}
                  </button>
                </>
              )}
            </div>
          </div>
        </div>
      )}

      {receiptModal && (
        <div
          role="dialog"
          aria-modal="true"
          className="fixed inset-0 z-50 bg-black/40 flex items-center justify-center p-4"
        >
          <div className="bg-white rounded-2xl max-w-sm w-full p-6 shadow-xl">
            <div className="text-center pb-4 border-b border-dashed border-[var(--border-strong)]">
              <div className="text-sm font-semibold text-[var(--ink-primary)]">
                {outlet?.display_name || 'Kantin Nusantara'}
              </div>
              <div className="text-xs text-[var(--ink-muted)] mt-0.5">
                Pembayaran lunas · Masuk dapur
              </div>
              <div className="mt-3 text-xs text-[var(--ink-muted)]">Nomor antrean</div>
              <div className="font-mono-num text-4xl font-semibold text-[var(--brand)]">
                {receiptModal.order.queue_code}
              </div>
            </div>

            <div className="py-4 space-y-1.5 text-xs border-b border-dashed border-[var(--border-strong)]">
              {receiptModal.order.items.map((it) => (
                <div key={it.id} className="flex justify-between gap-2">
                  <span>
                    {it.quantity}x {it.item_name}
                  </span>
                  <span className="tabular-nums font-medium">
                    {formatRupiah(it.line_total_idr)}
                  </span>
                </div>
              ))}
            </div>

            <div className="py-3 space-y-1 text-xs">
              <div className="flex justify-between font-semibold text-sm text-[var(--ink-primary)]">
                <span>Total</span>
                <span className="tabular-nums">{formatRupiah(receiptModal.order.total_idr)}</span>
              </div>
              {receiptModal.order.payment_method === 'cash' && (
                <>
                  <div className="flex justify-between text-[var(--ink-secondary)]">
                    <span>Tunai diterima</span>
                    <span className="tabular-nums">
                      {formatRupiah(receiptModal.cash_received_idr)}
                    </span>
                  </div>
                  <div className="flex justify-between text-[var(--brand)] font-medium">
                    <span>Kembalian</span>
                    <span className="tabular-nums">{formatRupiah(receiptModal.change_idr)}</span>
                  </div>
                </>
              )}
            </div>

            <div className="mt-4 flex gap-2 no-print">
              <button
                type="button"
                onClick={() => window.print()}
                className="flex-1 h-10 rounded-xl border border-[var(--border-strong)] text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--bg-subtle)] inline-flex items-center justify-center gap-1.5"
              >
                <Printer className="w-4 h-4" strokeWidth={1.6} />
                Cetak struk
              </button>
              <button
                type="button"
                onClick={() => setReceiptModal(null)}
                className="flex-1 h-10 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium"
              >
                Selesai
              </button>
            </div>
          </div>
        </div>
      )}
    </AppShell>
  );
}
