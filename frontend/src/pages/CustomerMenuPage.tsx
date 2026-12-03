import { useEffect, useMemo, useRef, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import {
  ArrowLeft,
  Banknote,
  Check,
  Clock,
  FileText,
  Home,
  Minus,
  Pencil,
  Plus,
  QrCode,
  Search,
  ShoppingBag,
  UtensilsCrossed,
  X,
} from 'lucide-react';
import { api } from '../lib/api';
import { formatRupiah } from '../lib/format';
import type { MenuItemView, StorefrontResponse } from '../types/pos';

interface CartEntry {
  key: string;
  item: MenuItemView;
  quantity: number;
  choiceIds: string[];
  choiceLabels: string[];
  unitPriceIdr: number;
  itemNote: string;
}

const FALLBACK_PHOTOS: Record<string, string> = {
  'Mie Goreng Pedas': '/images/menu/mie-goreng-pedas.jpg',
  'Mie Kuah Ayam': '/images/menu/mie-kuah-ayam.jpg',
  'Nasi Goreng Telur': '/images/menu/nasi-goreng-telur.jpg',
  'Nasi Ayam Geprek': '/images/menu/nasi-ayam-geprek.jpg',
  'Soto Ayam Lamongan': '/images/menu/soto-ayam-lamongan.jpg',
  'Pangsit Goreng (5 pcs)': '/images/menu/pangsit-goreng.jpg',
  'Tahu Crispy Cabai Garam': '/images/menu/tahu-crispy-cabai-garam.jpg',
  'Kentang Goreng': '/images/menu/kentang-goreng.jpg',
  'Pisang Goreng Keju': '/images/menu/pisang-goreng-keju.jpg',
  'Es Teh Manis': '/images/menu/es-teh-manis.jpg',
  'Es Jeruk Peras': '/images/menu/es-jeruk-peras.jpg',
  'Air Mineral': '/images/menu/air-mineral.jpg',
};

function getItemPhoto(item: MenuItemView): string {
  return item.photo_url || FALLBACK_PHOTOS[item.name] || '/images/menu/nasi-ayam-geprek.jpg';
}

export function CustomerMenuPage({ mode }: { mode: 'table' | 'counter' }) {
  const { qrToken, slug } = useParams();
  const navigate = useNavigate();

  const [data, setData] = useState<StorefrontResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  // Storefront view vs dedicated Order Review screen (ESB-inspired 2-step flow)
  const [step, setStep] = useState<'menu' | 'review'>('menu');
  const [activeTab, setActiveTab] = useState<string>('RECOMMENDED');
  const [searchOpen, setSearchOpen] = useState(false);
  const [search, setSearch] = useState('');

  const [cart, setCart] = useState<CartEntry[]>([]);

  // Item customization bottom sheet
  const [draftItem, setDraftItem] = useState<MenuItemView | null>(null);
  const [editingKey, setEditingKey] = useState<string | null>(null);
  const [draftQty, setDraftQty] = useState(1);
  const [draftChoices, setDraftChoices] = useState<Record<string, string[]>>({});
  const [draftNote, setDraftNote] = useState('');

  // Order review fields
  const [nickname, setNickname] = useState('');
  const [orderNotes, setOrderNotes] = useState('');
  const [paymentMethod, setPaymentMethod] = useState<'qris' | 'cash'>('qris');
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const sectionRefs = useRef<Record<string, HTMLElement | null>>({});

  useEffect(() => {
    setLoading(true);
    setError(null);
    const req =
      mode === 'table'
        ? api.getTableMenu(qrToken || '')
        : api.getCounterMenu(slug || 'demo');
    req
      .then((res) => setData(res))
      .catch((err) =>
        setError(err instanceof Error ? err.message : 'Gagal memuat menu outlet.')
      )
      .finally(() => setLoading(false));
  }, [mode, qrToken, slug]);

  // Close sheet with Escape key (R-32)
  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if (e.key === 'Escape' && draftItem) {
        setDraftItem(null);
        setEditingKey(null);
      }
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [draftItem]);

  const recommendedItems = useMemo(() => {
    if (!data) return [];
    const avail = data.menu_items.filter((m) => m.is_available);
    const preferred = [
      'Nasi Ayam Geprek',
      'Mie Goreng Pedas',
      'Soto Ayam Lamongan',
      'Pangsit Goreng (5 pcs)',
      'Es Teh Manis',
    ];
    const picked = preferred
      .map((name) => avail.find((m) => m.name === name))
      .filter((m): m is MenuItemView => Boolean(m));
    return picked.length >= 3 ? picked : avail.slice(0, 5);
  }, [data]);

  const searchMatches = useMemo(() => {
    if (!data || !search.trim()) return [];
    const q = search.trim().toLowerCase();
    return data.menu_items.filter(
      (m) =>
        m.name.toLowerCase().includes(q) || m.description.toLowerCase().includes(q)
    );
  }, [data, search]);

  const relatedSuggestions = useMemo(() => {
    if (!data) return [];
    const inCartIds = new Set(cart.map((c) => c.item.id));
    return data.menu_items
      .filter((m) => m.is_available && !inCartIds.has(m.id))
      .slice(0, 6);
  }, [data, cart]);

  const subtotalIdr = useMemo(
    () => cart.reduce((acc, c) => acc + c.unitPriceIdr * c.quantity, 0),
    [cart]
  );
  const totalCount = useMemo(() => cart.reduce((acc, c) => acc + c.quantity, 0), [cart]);

  const serviceIdr = data ? Math.round((subtotalIdr * data.outlet.service_bps) / 10000) : 0;
  const taxIdr = data ? Math.round(((subtotalIdr + serviceIdr) * data.outlet.tax_bps) / 10000) : 0;
  const grandTotalIdr = subtotalIdr + serviceIdr + taxIdr;

  function qtyOfMenu(itemId: string): number {
    return cart.filter((c) => c.item.id === itemId).reduce((s, c) => s + c.quantity, 0);
  }

  function openItemSheet(item: MenuItemView, existing?: CartEntry) {
    if (!item.is_available) return;
    setDraftItem(item);
    setEditingKey(existing ? existing.key : null);
    setDraftQty(existing ? existing.quantity : 1);
    setDraftNote(existing ? existing.itemNote : '');

    const init: Record<string, string[]> = {};
    item.option_groups.forEach((g) => {
      if (existing) {
        const pickedInGroup = g.choices
          .filter((ch) => existing.choiceIds.includes(ch.id))
          .map((ch) => ch.id);
        if (pickedInGroup.length > 0) {
          init[g.id] = pickedInGroup;
          return;
        }
      }
      if (g.is_required) {
        const firstAvail = g.choices.find((c) => c.is_available);
        if (firstAvail) init[g.id] = [firstAvail.id];
      }
    });
    setDraftChoices(init);
  }

  function quickAddItem(item: MenuItemView) {
    if (!item.is_available) return;
    if (item.option_groups.length > 0) {
      openItemSheet(item);
      return;
    }
    const key = `${item.id}||`;
    setCart((prev) => {
      const idx = prev.findIndex((c) => c.key === key);
      if (idx >= 0) {
        const copy = [...prev];
        copy[idx] = { ...copy[idx], quantity: copy[idx].quantity + 1 };
        return copy;
      }
      return [
        ...prev,
        {
          key,
          item,
          quantity: 1,
          choiceIds: [],
          choiceLabels: [],
          unitPriceIdr: item.price_idr,
          itemNote: '',
        },
      ];
    });
  }

  function decrementMenu(item: MenuItemView) {
    setCart((prev) => {
      const idx = [...prev].reverse().findIndex((c) => c.item.id === item.id);
      if (idx < 0) return prev;
      const realIdx = prev.length - 1 - idx;
      const copy = [...prev];
      if (copy[realIdx].quantity <= 1) {
        copy.splice(realIdx, 1);
      } else {
        copy[realIdx] = { ...copy[realIdx], quantity: copy[realIdx].quantity - 1 };
      }
      return copy;
    });
  }

  function toggleChoice(groupId: string, choiceId: string, maxSelect: number) {
    setDraftChoices((prev) => {
      const curr = prev[groupId] || [];
      if (maxSelect === 1) {
        return { ...prev, [groupId]: [choiceId] };
      }
      if (curr.includes(choiceId)) {
        return { ...prev, [groupId]: curr.filter((id) => id !== choiceId) };
      }
      if (curr.length >= maxSelect) return prev;
      return { ...prev, [groupId]: [...curr, choiceId] };
    });
  }

  const draftUnitPrice = useMemo(() => {
    if (!draftItem) return 0;
    let delta = 0;
    for (const g of draftItem.option_groups) {
      const picked = draftChoices[g.id] || [];
      for (const cid of picked) {
        const ch = g.choices.find((c) => c.id === cid);
        if (ch) delta += ch.price_delta_idr;
      }
    }
    return draftItem.price_idr + delta;
  }, [draftItem, draftChoices]);

  function saveDraftToCart() {
    if (!draftItem) return;
    const selectedIds: string[] = [];
    const selectedLabels: string[] = [];
    let delta = 0;

    for (const g of draftItem.option_groups) {
      const picked = draftChoices[g.id] || [];
      if (g.is_required && picked.length === 0) return;
      for (const cid of picked) {
        const ch = g.choices.find((c) => c.id === cid);
        if (ch) {
          selectedIds.push(ch.id);
          selectedLabels.push(ch.name);
          delta += ch.price_delta_idr;
        }
      }
    }

    const note = draftNote.trim();
    const newKey = `${draftItem.id}|${[...selectedIds].sort().join(',')}|${note}`;
    const unitPriceIdr = draftItem.price_idr + delta;

    setCart((prev) => {
      const filtered = editingKey ? prev.filter((c) => c.key !== editingKey) : prev;
      const idx = filtered.findIndex((c) => c.key === newKey);
      if (idx >= 0) {
        const copy = [...filtered];
        copy[idx] = {
          ...copy[idx],
          quantity: editingKey ? draftQty : copy[idx].quantity + draftQty,
        };
        return copy;
      }
      return [
        ...filtered,
        {
          key: newKey,
          item: draftItem,
          quantity: draftQty,
          choiceIds: selectedIds,
          choiceLabels: selectedLabels,
          unitPriceIdr,
          itemNote: note,
        },
      ];
    });
    setDraftItem(null);
    setEditingKey(null);
  }

  function updateCartQty(key: string, delta: number) {
    setCart((prev) => {
      const next = prev
        .map((c) => (c.key === key ? { ...c, quantity: c.quantity + delta } : c))
        .filter((c) => c.quantity > 0);
      if (next.length === 0) setStep('menu');
      return next;
    });
  }

  function jumpToSection(tabKey: string) {
    setActiveTab(tabKey);
    const el = sectionRefs.current[tabKey];
    if (el) {
      el.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
  }

  async function submitOrder() {
    if (!data || cart.length === 0) return;
    setSubmitting(true);
    setSubmitError(null);
    try {
      const order = await api.createPublicOrder({
        outlet_slug: mode === 'counter' ? data.outlet.slug : undefined,
        qr_token: mode === 'table' ? qrToken : undefined,
        customer_nickname: nickname.trim(),
        payment_method: paymentMethod,
        notes: orderNotes.trim(),
        items: cart.map((c) => ({
          menu_item_id: c.item.id,
          quantity: c.quantity,
          choice_ids: c.choiceIds,
          item_note: c.itemNote,
        })),
      });
      navigate(`/pesanan/${order.tracking_token}`);
    } catch (err) {
      setSubmitError(err instanceof Error ? err.message : 'Gagal mengirim pesanan.');
    } finally {
      setSubmitting(false);
    }
  }

  if (loading) {
    return (
      <div className="min-h-screen bg-[var(--bg-page)] flex items-center justify-center p-6">
        <div className="max-w-[520px] w-full bg-white border border-[var(--border-hairline)] rounded-2xl p-6 space-y-4">
          <div className="h-40 rounded-xl bg-[var(--bg-subtle)]" />
          <div className="h-5 w-48 rounded bg-[var(--bg-subtle)]" />
          <div className="grid grid-cols-2 gap-3">
            <div className="h-44 rounded-xl bg-[var(--bg-subtle)]" />
            <div className="h-44 rounded-xl bg-[var(--bg-subtle)]" />
          </div>
        </div>
      </div>
    );
  }

  if (error || !data) {
    return (
      <div className="min-h-screen bg-[var(--bg-page)] flex items-center justify-center p-6">
        <div className="bg-white rounded-2xl border border-[var(--border-hairline)] p-7 max-w-sm w-full text-center space-y-3">
          <UtensilsCrossed className="w-8 h-8 text-[var(--ink-muted)] mx-auto" strokeWidth={1.5} />
          <h1 className="text-lg font-semibold text-[var(--ink-primary)]">Menu tidak tersedia</h1>
          <p className="text-sm text-[var(--ink-secondary)]">
            {error || 'Kode QR meja tidak dikenali.'}
          </p>
          <Link
            to="/"
            className="inline-flex items-center justify-center px-4 h-11 rounded-xl bg-[var(--brand)] text-white text-sm font-medium"
          >
            Kembali ke beranda
          </Link>
        </div>
      </div>
    );
  }

  /* =========================================================================
     VIEW 2: DEDICATED ORDER REVIEW SCREEN (ESB-inspired, Original Identity)
     ========================================================================= */
  if (step === 'review') {
    return (
      <div className="min-h-screen bg-[var(--bg-page)] flex justify-center">
        <div className="w-full max-w-[520px] min-h-screen bg-[var(--bg-surface)] sm:border-x sm:border-[var(--border-hairline)] flex flex-col pb-32 view-enter">
          {/* Top navigation header */}
          <header className="sticky top-0 z-20 bg-white border-b border-[var(--border-hairline)] h-14 px-4 flex items-center gap-3">
            <button
              type="button"
              onClick={() => setStep('menu')}
              aria-label="Kembali ke daftar menu"
              className="w-10 h-10 -ml-2 rounded-xl flex items-center justify-center text-[var(--ink-primary)] hover:bg-[var(--bg-subtle)] transition-colors"
            >
              <ArrowLeft className="w-5 h-5" strokeWidth={1.75} />
            </button>
            <h1 className="text-base font-semibold text-[var(--ink-primary)]">Pesanan Anda</h1>
          </header>

          <main className="flex-1 px-4 py-4 space-y-6">
            {/* Order Type strip */}
            <div className="rounded-xl border border-[var(--brand-border)] bg-[var(--brand-soft)] px-4 py-3 flex items-center justify-between gap-2">
              <span className="text-sm text-[var(--ink-secondary)]">Tipe pesanan</span>
              <span className="inline-flex items-center gap-1.5 text-sm font-semibold text-[var(--brand)]">
                {data.table ? `Makan di tempat (${data.table.label})` : 'Pesan bungkus'}
                <Check className="w-4 h-4" strokeWidth={2} />
              </span>
            </div>

            {/* Complementary Upsell Rail */}
            {relatedSuggestions.length > 0 && (
              <section>
                <h2 className="text-sm font-semibold text-[var(--ink-primary)] mb-3">
                  Tambah pelengkap
                </h2>
                <div className="flex gap-3 overflow-x-auto no-scrollbar pb-1 -mx-4 px-4">
                  {relatedSuggestions.map((m) => (
                    <div
                      key={m.id}
                      className="w-[228px] shrink-0 rounded-xl border border-[var(--border-hairline)] bg-white p-2.5 flex items-center gap-3"
                    >
                      <img
                        src={getItemPhoto(m)}
                        alt={m.name}
                        width={56}
                        height={56}
                        className="w-14 h-14 rounded-lg object-cover bg-[var(--bg-subtle)] shrink-0"
                      />
                      <div className="min-w-0 flex-1">
                        <div className="text-xs font-medium text-[var(--ink-primary)] line-clamp-1">
                          {m.name}
                        </div>
                        <div className="text-xs font-semibold text-[var(--ink-secondary)] mt-1 tabular-nums">
                          {formatRupiah(m.price_idr)}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => quickAddItem(m)}
                        aria-label={`Tambah ${m.name}`}
                        className="w-8 h-8 rounded-full border border-[var(--brand)] text-[var(--brand)] hover:bg-[var(--brand-soft)] flex items-center justify-center shrink-0 transition-colors"
                      >
                        <Plus className="w-4 h-4" strokeWidth={2} />
                      </button>
                    </div>
                  ))}
                </div>
              </section>
            )}

            {/* Ordered Items List */}
            <section>
              <div className="flex items-center justify-between mb-3">
                <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
                  Menu dipesan ({totalCount})
                </h2>
                <button
                  type="button"
                  onClick={() => setStep('menu')}
                  className="px-3 h-8 rounded-lg border border-[var(--brand-border)] bg-[var(--brand-soft)] text-xs font-medium text-[var(--brand)] hover:bg-[#dfeee7] transition-colors"
                >
                  + Tambah menu
                </button>
              </div>

              <div className="divide-y divide-[var(--border-hairline)] border-y border-[var(--border-hairline)]">
                {cart.map((c) => (
                  <div key={c.key} className="py-4 space-y-2.5">
                    <div className="flex items-start justify-between gap-3">
                      <div className="min-w-0">
                        <div className="text-sm font-semibold text-[var(--ink-primary)]">
                          {c.item.name}
                        </div>
                        {c.choiceLabels.length > 0 && (
                          <div className="text-xs text-[var(--ink-secondary)] mt-0.5">
                            {c.choiceLabels.join(', ')}
                          </div>
                        )}
                      </div>
                      <button
                        type="button"
                        onClick={() => openItemSheet(c.item, c)}
                        className="inline-flex items-center gap-1 px-2.5 h-7 rounded-lg border border-[var(--border-hairline)] text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--bg-subtle)] shrink-0 transition-colors"
                      >
                        <Pencil className="w-3 h-3" strokeWidth={1.75} />
                        Ubah
                      </button>
                    </div>

                    <div className="flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                      <FileText className="w-3.5 h-3.5 shrink-0" strokeWidth={1.5} />
                      <span>{c.itemNote || 'Belum ada catatan item'}</span>
                    </div>

                    <div className="flex items-center justify-between pt-1">
                      <span className="text-sm font-semibold text-[var(--ink-primary)] tabular-nums">
                        {formatRupiah(c.unitPriceIdr * c.quantity)}
                      </span>
                      <div className="flex items-center gap-3">
                        <button
                          type="button"
                          onClick={() => updateCartQty(c.key, -1)}
                          aria-label={`Kurangi ${c.item.name}`}
                          className="w-8 h-8 rounded-full border border-[var(--border-strong)] flex items-center justify-center text-[var(--ink-primary)] hover:bg-[var(--bg-subtle)] transition-colors"
                        >
                          <Minus className="w-3.5 h-3.5" strokeWidth={2} />
                        </button>
                        <span className="min-w-[20px] text-center text-sm font-semibold tabular-nums">
                          {c.quantity}
                        </span>
                        <button
                          type="button"
                          onClick={() => updateCartQty(c.key, 1)}
                          aria-label={`Tambah ${c.item.name}`}
                          className="w-8 h-8 rounded-full border border-[var(--brand)] bg-[var(--brand-soft)] flex items-center justify-center text-[var(--brand)] hover:bg-[#dcece4] transition-colors"
                        >
                          <Plus className="w-3.5 h-3.5" strokeWidth={2} />
                        </button>
                      </div>
                    </div>
                  </div>
                ))}
              </div>
            </section>

            {/* Inline Guest Name & Notes */}
            <section className="space-y-3">
              <div>
                <label
                  htmlFor="order-nickname"
                  className="block text-xs font-medium text-[var(--ink-secondary)] mb-1.5"
                >
                  Nama panggilan (opsional)
                </label>
                <input
                  id="order-nickname"
                  type="text"
                  value={nickname}
                  onChange={(e) => setNickname(e.target.value)}
                  maxLength={40}
                  placeholder="Contoh: Adam"
                  className="w-full h-11 px-3.5 rounded-xl border border-[var(--border-hairline)] bg-[var(--bg-page)] text-sm text-[var(--ink-primary)] placeholder:text-[var(--ink-muted)] focus:bg-white focus:border-[var(--brand)] focus:outline-none"
                />
              </div>

              <div>
                <label
                  htmlFor="order-notes"
                  className="block text-xs font-medium text-[var(--ink-secondary)] mb-1.5"
                >
                  Catatan tambahan untuk dapur
                </label>
                <input
                  id="order-notes"
                  type="text"
                  value={orderNotes}
                  onChange={(e) => setOrderNotes(e.target.value)}
                  maxLength={200}
                  placeholder="Contoh: minta sendok 2, sambal dipisah"
                  className="w-full h-11 px-3.5 rounded-xl border border-[var(--border-hairline)] bg-[var(--bg-page)] text-sm text-[var(--ink-primary)] placeholder:text-[var(--ink-muted)] focus:bg-white focus:border-[var(--brand)] focus:outline-none"
                />
              </div>
            </section>

            {/* Payment Method Choice */}
            <section>
              <h2 className="text-sm font-semibold text-[var(--ink-primary)] mb-2.5">
                Metode pembayaran
              </h2>
              <div className="grid grid-cols-2 gap-3">
                <button
                  type="button"
                  onClick={() => setPaymentMethod('qris')}
                  className={`p-3.5 rounded-xl border text-left transition-colors ${
                    paymentMethod === 'qris'
                      ? 'border-[var(--brand)] bg-[var(--brand-soft)]'
                      : 'border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-page)]'
                  }`}
                >
                  <QrCode className="w-5 h-5 text-[var(--brand)] mb-2" strokeWidth={1.6} />
                  <div className="text-sm font-semibold text-[var(--ink-primary)]">QRIS</div>
                  <div className="text-xs text-[var(--ink-secondary)] mt-0.5">
                    Otomatis masuk antrean dapur
                  </div>
                </button>
                <button
                  type="button"
                  onClick={() => setPaymentMethod('cash')}
                  className={`p-3.5 rounded-xl border text-left transition-colors ${
                    paymentMethod === 'cash'
                      ? 'border-[var(--brand)] bg-[var(--brand-soft)]'
                      : 'border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-page)]'
                  }`}
                >
                  <Banknote className="w-5 h-5 text-[var(--ink-primary)] mb-2" strokeWidth={1.6} />
                  <div className="text-sm font-semibold text-[var(--ink-primary)]">
                    Tunai di kasir
                  </div>
                  <div className="text-xs text-[var(--ink-secondary)] mt-0.5">
                    Tunjukkan kode tagihan
                  </div>
                </button>
              </div>
            </section>

            {/* Payment Summary Card */}
            <section className="rounded-2xl border border-[var(--border-hairline)] bg-white p-4 space-y-2.5">
              <h2 className="text-sm font-semibold text-[var(--ink-primary)] text-center pb-2">
                Rincian pembayaran
              </h2>
              <div className="flex justify-between text-sm text-[var(--ink-secondary)]">
                <span>Subtotal ({totalCount} menu)</span>
                <span className="tabular-nums font-medium text-[var(--ink-primary)]">
                  {formatRupiah(subtotalIdr)}
                </span>
              </div>
              {serviceIdr > 0 && (
                <div className="flex justify-between text-sm text-[var(--ink-secondary)]">
                  <span>Biaya layanan</span>
                  <span className="tabular-nums font-medium text-[var(--ink-primary)]">
                    {formatRupiah(serviceIdr)}
                  </span>
                </div>
              )}
              {taxIdr > 0 && (
                <div className="flex justify-between text-sm text-[var(--ink-secondary)]">
                  <span>Pajak</span>
                  <span className="tabular-nums font-medium text-[var(--ink-primary)]">
                    {formatRupiah(taxIdr)}
                  </span>
                </div>
              )}
              <div className="receipt-divider pt-3 flex justify-between items-center text-base font-semibold">
                <span className="text-[var(--ink-primary)]">Total</span>
                <span className="text-[var(--brand)] tabular-nums">
                  {formatRupiah(grandTotalIdr)}
                </span>
              </div>
            </section>

            {submitError && (
              <div className="rounded-xl bg-[var(--status-red-bg)] border border-[var(--status-red-border)] px-4 py-3 text-xs font-medium text-[var(--status-red-ink)]">
                {submitError}
              </div>
            )}
          </main>

          {/* Sticky Bottom Payment Bar */}
          <div className="fixed bottom-0 left-1/2 -translate-x-1/2 w-full max-w-[520px] bg-white border-t border-[var(--border-hairline)] px-4 py-3.5 flex items-center justify-between gap-4 z-30 shadow-[0_-4px_16px_rgba(28,25,23,0.06)]">
            <div>
              <div className="text-xs text-[var(--ink-secondary)]">Total pembayaran</div>
              <div className="text-lg font-semibold text-[var(--ink-primary)] tabular-nums leading-tight">
                {formatRupiah(grandTotalIdr)}
              </div>
            </div>
            <button
              type="button"
              disabled={submitting || !data.outlet.accepting_orders}
              onClick={() => void submitOrder()}
              className="px-6 h-12 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] disabled:opacity-50 text-white text-sm font-semibold transition-colors active:scale-[0.98]"
            >
              {submitting ? 'Memproses...' : 'Lanjut pembayaran'}
            </button>
          </div>
        </div>
      </div>
    );
  }

  /* =========================================================================
     VIEW 1: MOBILE-FIRST STOREFRONT MENU (ESB-inspired flow, Original Brand)
     ========================================================================= */
  return (
    <div className="min-h-screen bg-[var(--bg-page)] flex justify-center">
      <div className="w-full max-w-[520px] min-h-screen bg-[var(--bg-surface)] sm:border-x sm:border-[var(--border-hairline)] pb-28 view-enter">
        {/* Top Photographic Hero Banner (Real Dishes Collage) */}
        <div className="relative h-[176px] w-full overflow-hidden bg-[var(--bg-subtle)]">
          <div className="grid grid-cols-3 h-full w-full gap-0.5 bg-white">
            <img
              src="/images/menu/nasi-ayam-geprek.jpg"
              alt="Nasi Ayam Geprek Kantin Nusantara"
              fetchPriority="high"
              className="w-full h-full object-cover"
            />
            <img
              src="/images/menu/mie-kuah-ayam.jpg"
              alt="Mie Kuah Ayam Kantin Nusantara"
              fetchPriority="high"
              className="w-full h-full object-cover"
            />
            <img
              src="/images/menu/es-teh-manis.jpg"
              alt="Es Teh Manis Kantin Nusantara"
              fetchPriority="high"
              className="w-full h-full object-cover"
            />
          </div>
          <div className="absolute inset-x-0 top-0 h-20 bg-gradient-to-b from-black/35 to-transparent pointer-events-none" />

          {/* Floating circular actions (Search + Home/Hub) */}
          <div className="absolute top-3.5 inset-x-4 flex items-center justify-between">
            <Link
              to="/"
              aria-label="Kembali ke beranda"
              className="w-10 h-10 rounded-full bg-white/95 text-[var(--ink-primary)] shadow-sm flex items-center justify-center hover:bg-white transition-colors"
            >
              <Home className="w-4.5 h-4.5" strokeWidth={1.75} />
            </Link>
            <button
              type="button"
              onClick={() => setSearchOpen((v) => !v)}
              aria-label="Cari menu"
              className="w-10 h-10 rounded-full bg-white/95 text-[var(--ink-primary)] shadow-sm flex items-center justify-center hover:bg-white transition-colors"
            >
              {searchOpen ? (
                <X className="w-4.5 h-4.5" strokeWidth={1.75} />
              ) : (
                <Search className="w-4.5 h-4.5" strokeWidth={1.75} />
              )}
            </button>
          </div>
        </div>

        {/* Overlapping Outlet Identity Card + Table Indicator */}
        <div className="px-4 -mt-7 relative z-10 space-y-3">
          <div className="bg-white rounded-2xl border border-[var(--border-hairline)] shadow-[var(--shadow-sm)] px-4 py-3.5">
            <div className="flex items-start justify-between gap-2">
              <div>
                <h1 className="text-lg font-semibold text-[var(--ink-primary)] leading-snug">
                  {data.outlet.display_name}
                </h1>
                <p className="text-xs text-[var(--ink-secondary)] mt-0.5">
                  Buka hari ini, 08.00 - 22.00 · {data.outlet.address}
                </p>
              </div>
              {data.outlet.is_demo && (
                <span className="px-2 py-0.5 rounded-md bg-[var(--status-amber-bg)] text-[var(--status-amber-ink)] text-[11px] font-medium shrink-0">
                  Demo
                </span>
              )}
            </div>
          </div>

          {/* Crisp Table Number Strip */}
          <div className="rounded-xl bg-[var(--brand-soft)] border border-[var(--brand-border)] px-4 py-2.5 text-center text-sm font-medium text-[var(--brand)]">
            {data.table
              ? `Nomor meja: ${data.table.label} · Makan di tempat`
              : 'Pesanan bungkus · Ambil di konter'}
          </div>

          {!data.outlet.accepting_orders && (
            <div className="rounded-xl bg-[var(--status-amber-bg)] border border-[var(--status-amber-border)] px-4 py-2.5 text-xs text-[var(--status-amber-ink)]">
              Pesanan mandiri sedang dijeda sementara. Silakan pesan langsung di kasir.
            </div>
          )}

          {searchOpen && (
            <div className="relative">
              <Search
                className="w-4 h-4 text-[var(--ink-muted)] absolute left-3.5 top-1/2 -translate-y-1/2"
                strokeWidth={1.6}
              />
              <input
                type="search"
                autoFocus
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Cari menu"
                className="w-full h-11 pl-10 pr-4 rounded-xl border border-[var(--border-strong)] bg-white text-sm text-[var(--ink-primary)] placeholder:text-[var(--ink-muted)] focus:border-[var(--brand)] focus:outline-none"
              />
            </div>
          )}
        </div>

        {/* Sticky Underline Category Tabs (ESB-inspired scannable navigation) */}
        <nav
          aria-label="Kategori menu"
          className="sticky top-0 z-20 bg-white border-b border-[var(--border-hairline)] mt-4 px-4 flex items-center gap-6 overflow-x-auto no-scrollbar"
        >
          <button
            type="button"
            onClick={() => jumpToSection('RECOMMENDED')}
            className={`py-3 text-sm font-medium shrink-0 border-b-2 transition-colors ${
              activeTab === 'RECOMMENDED'
                ? 'border-[var(--brand)] text-[var(--ink-primary)]'
                : 'border-transparent text-[var(--ink-muted)] hover:text-[var(--ink-primary)]'
            }`}
          >
            Rekomendasi
          </button>
          {data.categories.map((cat) => (
            <button
              key={cat.id}
              type="button"
              onClick={() => jumpToSection(cat.id)}
              className={`py-3 text-sm font-medium shrink-0 border-b-2 transition-colors ${
                activeTab === cat.id
                  ? 'border-[var(--brand)] text-[var(--ink-primary)]'
                  : 'border-transparent text-[var(--ink-muted)] hover:text-[var(--ink-primary)]'
              }`}
            >
              {cat.name}
            </button>
          ))}
        </nav>

        {/* Main Menu Content */}
        <main className="px-4 py-5 space-y-8">
          {search.trim() ? (
            <section>
              <h2 className="text-base font-semibold text-[var(--ink-primary)] mb-3">
                Hasil pencarian ({searchMatches.length})
              </h2>
              {searchMatches.length === 0 ? (
                <div className="rounded-xl border border-[var(--border-hairline)] p-8 text-center text-sm text-[var(--ink-muted)]">
                  Menu tidak ditemukan. Coba kata kunci lain.
                </div>
              ) : (
                <div className="grid grid-cols-2 gap-3">
                  {searchMatches.map((item) => (
                    <MenuPhotoCard
                      key={item.id}
                      item={item}
                      qty={qtyOfMenu(item.id)}
                      onOpen={() => openItemSheet(item)}
                      onQuickAdd={() => quickAddItem(item)}
                      onDecrement={() => decrementMenu(item)}
                    />
                  ))}
                </div>
              )}
            </section>
          ) : (
            <>
              {/* Horizontal Recommended Rail */}
              <section
                ref={(el) => {
                  sectionRefs.current['RECOMMENDED'] = el;
                }}
                className="scroll-mt-14"
              >
                <div className="flex items-baseline justify-between mb-3">
                  <h2 className="text-base font-semibold text-[var(--ink-primary)]">
                    Rekomendasi hari ini
                  </h2>
                  <span className="text-xs text-[var(--ink-muted)]">Favorit pelanggan</span>
                </div>
                <div className="flex gap-3 overflow-x-auto no-scrollbar pb-1 -mx-4 px-4">
                  {recommendedItems.map((item) => (
                    <div key={item.id} className="w-[168px] shrink-0">
                      <MenuPhotoCard
                        item={item}
                        qty={qtyOfMenu(item.id)}
                        onOpen={() => openItemSheet(item)}
                        onQuickAdd={() => quickAddItem(item)}
                        onDecrement={() => decrementMenu(item)}
                      />
                    </div>
                  ))}
                </div>
              </section>

              {/* Category Sections — 2-Column Photo Grid */}
              {data.categories.map((cat) => {
                const catItems = data.menu_items.filter((m) => m.category_id === cat.id);
                if (catItems.length === 0) return null;
                return (
                  <section
                    key={cat.id}
                    ref={(el) => {
                      sectionRefs.current[cat.id] = el;
                    }}
                    className="scroll-mt-14"
                  >
                    <div className="flex items-baseline justify-between mb-3">
                      <h2 className="text-base font-semibold text-[var(--ink-primary)]">
                        {cat.name}
                      </h2>
                      <span className="text-xs text-[var(--ink-muted)] tabular-nums">
                        {catItems.length} menu
                      </span>
                    </div>
                    <div className="grid grid-cols-2 gap-3">
                      {catItems.map((item) => (
                        <MenuPhotoCard
                          key={item.id}
                          item={item}
                          qty={qtyOfMenu(item.id)}
                          onOpen={() => openItemSheet(item)}
                          onQuickAdd={() => quickAddItem(item)}
                          onDecrement={() => decrementMenu(item)}
                        />
                      ))}
                    </div>
                  </section>
                );
              })}
            </>
          )}
        </main>

        {/* Sticky Floating Cart Bar */}
        {totalCount > 0 && (
          <div className="fixed bottom-4 left-1/2 -translate-x-1/2 w-full max-w-[520px] px-4 z-30">
            <button
              type="button"
              onClick={() => {
                setStep('review');
                window.scrollTo({ top: 0, behavior: 'instant' });
              }}
              className="w-full h-13 px-4 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white shadow-[var(--shadow-md)] flex items-center justify-between transition-colors active:scale-[0.98]"
            >
              <div className="flex items-center gap-2.5">
                <span className="min-w-[26px] h-6.5 px-1.5 rounded-lg bg-white/15 text-xs font-semibold flex items-center justify-center tabular-nums">
                  {totalCount}
                </span>
                <span className="text-sm font-medium inline-flex items-center gap-1.5">
                  <ShoppingBag className="w-4 h-4" strokeWidth={1.75} />
                  Lihat pesanan
                </span>
              </div>
              <span className="text-sm font-semibold tabular-nums">
                {formatRupiah(grandTotalIdr)}
              </span>
            </button>
          </div>
        )}

        {/* Item Customization Bottom Sheet */}
        {draftItem && (
          <div
            role="dialog"
            aria-modal="true"
            aria-label={draftItem.name}
            className="fixed inset-0 z-50 bg-black/40 flex items-end sm:items-center justify-center p-0 sm:p-4"
          >
            <div className="bg-white rounded-t-2xl sm:rounded-2xl max-w-[520px] w-full max-h-[88vh] flex flex-col overflow-hidden shadow-xl">
              <div className="relative h-44 bg-[var(--bg-subtle)] shrink-0">
                <img
                  src={getItemPhoto(draftItem)}
                  alt={draftItem.name}
                  className="w-full h-full object-cover"
                />
                <button
                  type="button"
                  onClick={() => {
                    setDraftItem(null);
                    setEditingKey(null);
                  }}
                  aria-label="Tutup"
                  className="absolute top-3 right-3 w-9 h-9 rounded-full bg-white/95 text-[var(--ink-primary)] shadow-sm flex items-center justify-center hover:bg-white transition-colors"
                >
                  <X className="w-4.5 h-4.5" strokeWidth={1.75} />
                </button>
              </div>

              <div className="p-5 overflow-y-auto space-y-5 flex-1">
                <div>
                  <div className="flex items-start justify-between gap-3">
                    <h3 className="text-lg font-semibold text-[var(--ink-primary)]">
                      {draftItem.name}
                    </h3>
                    <span className="text-base font-semibold text-[var(--brand)] tabular-nums shrink-0">
                      {formatRupiah(draftItem.price_idr)}
                    </span>
                  </div>
                  {draftItem.description && (
                    <p className="text-sm text-[var(--ink-secondary)] mt-1 leading-relaxed">
                      {draftItem.description}
                    </p>
                  )}
                  <div className="mt-2 inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                    <Clock className="w-3.5 h-3.5" strokeWidth={1.5} />
                    Estimasi saji {draftItem.prep_minutes} menit
                  </div>
                </div>

                {draftItem.option_groups.map((group) => {
                  const picked = draftChoices[group.id] || [];
                  return (
                    <div key={group.id} className="pt-4 border-t border-[var(--border-hairline)]">
                      <div className="flex items-center justify-between mb-2.5">
                        <span className="text-sm font-semibold text-[var(--ink-primary)]">
                          {group.name}
                        </span>
                        <span className="text-xs text-[var(--ink-muted)]">
                          {group.is_required ? 'Wajib pilih 1' : `Opsional, maks ${group.max_select}`}
                        </span>
                      </div>
                      <div className="space-y-2">
                        {group.choices.map((ch) => {
                          const checked = picked.includes(ch.id);
                          return (
                            <button
                              key={ch.id}
                              type="button"
                              disabled={!ch.is_available}
                              onClick={() => toggleChoice(group.id, ch.id, group.max_select)}
                              className={`w-full min-h-[44px] flex items-center justify-between px-3.5 py-2.5 rounded-xl border text-sm transition-colors ${
                                checked
                                  ? 'border-[var(--brand)] bg-[var(--brand-soft)] text-[var(--ink-primary)] font-medium'
                                  : 'border-[var(--border-hairline)] bg-white text-[var(--ink-secondary)] hover:bg-[var(--bg-page)]'
                              } disabled:opacity-45`}
                            >
                              <span>{ch.name}</span>
                              <span className="text-xs text-[var(--ink-muted)] tabular-nums">
                                {ch.price_delta_idr > 0
                                  ? `+${formatRupiah(ch.price_delta_idr)}`
                                  : 'Gratis'}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  );
                })}

                <div className="pt-4 border-t border-[var(--border-hairline)]">
                  <label
                    htmlFor="item-note-input"
                    className="block text-xs font-medium text-[var(--ink-secondary)] mb-1.5"
                  >
                    Catatan untuk dapur (opsional)
                  </label>
                  <input
                    id="item-note-input"
                    type="text"
                    value={draftNote}
                    onChange={(e) => setDraftNote(e.target.value)}
                    maxLength={120}
                    placeholder="Contoh: tanpa daun bawang, es dipisah"
                    className="w-full h-11 px-3.5 rounded-xl border border-[var(--border-hairline)] bg-[var(--bg-page)] text-sm focus:bg-white focus:border-[var(--brand)] focus:outline-none"
                  />
                </div>
              </div>

              <div className="p-4 border-t border-[var(--border-hairline)] bg-white flex items-center gap-3">
                <div className="flex items-center gap-2 border border-[var(--border-hairline)] rounded-xl p-1">
                  <button
                    type="button"
                    onClick={() => setDraftQty((q) => Math.max(1, q - 1))}
                    aria-label="Kurangi jumlah"
                    className="w-9 h-9 rounded-lg hover:bg-[var(--bg-subtle)] flex items-center justify-center"
                  >
                    <Minus className="w-4 h-4" strokeWidth={1.75} />
                  </button>
                  <span className="w-7 text-center text-sm font-semibold tabular-nums">
                    {draftQty}
                  </span>
                  <button
                    type="button"
                    onClick={() => setDraftQty((q) => Math.min(20, q + 1))}
                    aria-label="Tambah jumlah"
                    className="w-9 h-9 rounded-lg hover:bg-[var(--bg-subtle)] flex items-center justify-center"
                  >
                    <Plus className="w-4 h-4" strokeWidth={1.75} />
                  </button>
                </div>

                <button
                  type="button"
                  onClick={saveDraftToCart}
                  className="flex-1 h-11 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-sm font-semibold transition-colors active:scale-[0.98] tabular-nums"
                >
                  {editingKey ? 'Simpan' : 'Tambah'} · {formatRupiah(draftUnitPrice * draftQty)}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

function MenuPhotoCard({
  item,
  qty,
  onOpen,
  onQuickAdd,
  onDecrement,
}: {
  item: MenuItemView;
  qty: number;
  onOpen: () => void;
  onQuickAdd: () => void;
  onDecrement: () => void;
}) {
  return (
    <article
      className={`bg-white rounded-2xl border border-[var(--border-hairline)] overflow-hidden flex flex-col h-full ${
        item.is_available ? '' : 'opacity-60'
      }`}
    >
      <button
        type="button"
        disabled={!item.is_available}
        onClick={onOpen}
        className="block w-full text-left group focus-visible:outline-none"
      >
        <div className="relative aspect-square w-full bg-[var(--bg-subtle)] overflow-hidden">
          <img
            src={getItemPhoto(item)}
            alt={item.name}
            loading="lazy"
            className="w-full h-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
          />
          {!item.is_available && (
            <span className="absolute top-2 left-2 px-2 py-0.5 rounded-md bg-[var(--status-red-bg)] text-[var(--status-red-ink)] text-[11px] font-medium">
              Habis
            </span>
          )}
          {qty > 0 && item.is_available && (
            <span className="absolute top-2 right-2 min-w-[24px] h-6 px-1.5 rounded-full bg-[var(--brand)] text-white text-xs font-semibold flex items-center justify-center tabular-nums">
              {qty}
            </span>
          )}
        </div>

        <div className="px-3 pt-2.5 pb-1">
          <h3 className="text-sm font-medium text-[var(--ink-primary)] line-clamp-2 leading-snug min-h-[38px]">
            {item.name}
          </h3>
          <div className="text-sm font-semibold text-[var(--ink-primary)] mt-1 tabular-nums">
            {formatRupiah(item.price_idr)}
          </div>
        </div>
      </button>

      <div className="px-3 pb-3 pt-2 mt-auto">
        {!item.is_available ? (
          <div className="h-9 rounded-lg bg-[var(--bg-subtle)] text-xs font-medium text-[var(--ink-muted)] flex items-center justify-center">
            Stok habis
          </div>
        ) : qty > 0 && item.option_groups.length === 0 ? (
          <div className="h-9 rounded-lg border border-[var(--brand)] bg-[var(--brand-soft)] flex items-center justify-between px-1">
            <button
              type="button"
              onClick={onDecrement}
              aria-label={`Kurangi ${item.name}`}
              className="w-7 h-7 rounded-md flex items-center justify-center text-[var(--brand)] hover:bg-white/70 transition-colors"
            >
              <Minus className="w-3.5 h-3.5" strokeWidth={2} />
            </button>
            <span className="text-xs font-semibold text-[var(--brand)] tabular-nums">{qty}</span>
            <button
              type="button"
              onClick={onQuickAdd}
              aria-label={`Tambah ${item.name}`}
              className="w-7 h-7 rounded-md flex items-center justify-center text-[var(--brand)] hover:bg-white/70 transition-colors"
            >
              <Plus className="w-3.5 h-3.5" strokeWidth={2} />
            </button>
          </div>
        ) : (
          <button
            type="button"
            onClick={onQuickAdd}
            className="w-full h-9 rounded-lg border border-[var(--brand-border)] text-xs font-semibold text-[var(--brand)] hover:bg-[var(--brand-soft)] transition-colors active:scale-[0.98]"
          >
            {qty > 0 ? `Tambah lagi (${qty})` : 'Tambah'}
          </button>
        )}
      </div>
    </article>
  );
}
