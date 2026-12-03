import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { QRCodeSVG } from 'qrcode.react';
import {
  CheckCircle2,
  ChefHat,
  Clock,
  CreditCard,
  Receipt,
  RefreshCw,
  Utensils,
} from 'lucide-react';
import { api, subscribeEvents } from '../lib/api';
import { formatRupiah, formatTimeWib } from '../lib/format';
import type { OrderView } from '../types/pos';

const STEPS = [
  { key: 'queued', label: 'Masuk antrean', icon: CreditCard },
  { key: 'preparing', label: 'Disiapkan', icon: ChefHat },
  { key: 'ready', label: 'Siap diambil', icon: Utensils },
  { key: 'completed', label: 'Selesai', icon: CheckCircle2 },
] as const;

function stepIndex(status: OrderView['kitchen_status']): number {
  switch (status) {
    case 'queued':
      return 0;
    case 'preparing':
      return 1;
    case 'ready':
      return 2;
    case 'completed':
      return 3;
    default:
      return -1;
  }
}

export function CustomerOrderPage() {
  const { trackingToken } = useParams();
  const [order, setOrder] = useState<OrderView | null>(null);
  const [loading, setLoading] = useState(true);
  const [simulating, setSimulating] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const orderIdRef = useRef<string | null>(null);

  const loadOrder = useCallback(async () => {
    if (!trackingToken) return;
    try {
      const res = await api.getPublicOrder(trackingToken);
      orderIdRef.current = res.id;
      setOrder(res);
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Pesanan tidak ditemukan.');
    } finally {
      setLoading(false);
    }
  }, [trackingToken]);

  useEffect(() => {
    void loadOrder();
    const unsub = subscribeEvents((ev) => {
      if (!ev.order_id || ev.order_id === orderIdRef.current || ev.kind === 'resync') {
        void loadOrder();
      }
    });
    const poll = setInterval(() => void loadOrder(), 6000);
    return () => {
      unsub();
      clearInterval(poll);
    };
  }, [loadOrder]);

  async function handleSimulateQris() {
    if (!trackingToken) return;
    setSimulating(true);
    try {
      const updated = await api.simulateQrisPaid(trackingToken);
      setOrder(updated);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal mensimulasikan pembayaran.');
    } finally {
      setSimulating(false);
    }
  }

  if (loading) {
    return (
      <div className="min-h-screen bg-[var(--bg-page)] flex items-center justify-center p-6">
        <div className="max-w-[520px] w-full bg-white rounded-2xl border border-[var(--border-hairline)] p-6 space-y-4">
          <div className="h-6 w-40 mx-auto rounded bg-[var(--bg-subtle)]" />
          <div className="h-44 w-44 mx-auto rounded-xl bg-[var(--bg-subtle)]" />
          <div className="h-10 w-full rounded-xl bg-[var(--bg-subtle)]" />
        </div>
      </div>
    );
  }

  if (!order) {
    return (
      <div className="min-h-screen bg-[var(--bg-page)] flex items-center justify-center p-6">
        <div className="bg-white rounded-2xl border border-[var(--border-hairline)] p-7 max-w-sm w-full text-center space-y-3">
          <h1 className="text-lg font-semibold text-[var(--ink-primary)]">
            Pesanan tidak ditemukan
          </h1>
          <p className="text-sm text-[var(--ink-secondary)]">{error}</p>
          <Link
            to="/o/demo"
            className="inline-flex items-center justify-center h-11 px-5 rounded-xl bg-[var(--brand)] text-white text-sm font-medium"
          >
            Kembali ke menu
          </Link>
        </div>
      </div>
    );
  }

  const isUnpaid = order.payment_status === 'unpaid';
  const isVoided = order.kitchen_status === 'voided';
  const currentStep = stepIndex(order.kitchen_status);

  return (
    <div className="min-h-screen bg-[var(--bg-page)] flex justify-center">
      <div className="w-full max-w-[520px] min-h-screen sm:py-6 px-4 py-5 space-y-4 view-enter">
        {/* Top Status / Ticket Card */}
        {isVoided ? (
          <section className="bg-white rounded-2xl border border-[var(--status-red-border)] p-6 text-center space-y-1.5">
            <h1 className="text-lg font-semibold text-[var(--status-red-ink)]">
              Pesanan dibatalkan
            </h1>
            <p className="text-sm text-[var(--ink-secondary)]">
              {order.void_reason || 'Pesanan ini telah dibatalkan oleh kasir atau pemilik.'}
            </p>
          </section>
        ) : isUnpaid ? (
          <section className="bg-white rounded-2xl border border-[var(--border-hairline)] shadow-[var(--shadow-sm)] p-6 text-center">
            <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-lg bg-[var(--status-amber-bg)] text-[var(--status-amber-ink)] text-xs font-medium">
              <Clock className="w-3.5 h-3.5" strokeWidth={1.75} />
              Menunggu pembayaran ({order.payment_method === 'qris' ? 'QRIS' : 'Tunai di kasir'})
            </span>

            <div className="mt-4 text-xs text-[var(--ink-muted)]">Kode tagihan</div>
            <h1 className="font-mono-num text-3xl font-semibold text-[var(--ink-primary)] tracking-wider mt-1">
              {order.bill_code}
            </h1>
            <p className="text-sm text-[var(--ink-secondary)] mt-1.5 max-w-xs mx-auto">
              {order.payment_method === 'cash'
                ? 'Tunjukkan kode tagihan atau QR di bawah ini kepada kasir untuk membayar.'
                : 'Scan kode QRIS di bawah ini untuk menyelesaikan pembayaran.'}
            </p>

            <div className="my-5 inline-flex p-4 rounded-2xl bg-white border border-[var(--border-hairline)]">
              <QRCodeSVG
                value={
                  order.payment_method === 'qris'
                    ? `DEMO-QRIS|${order.bill_code}|${order.total_idr}`
                    : order.bill_code
                }
                size={184}
                level="M"
              />
            </div>

            <div className="text-2xl font-semibold text-[var(--brand)] tabular-nums">
              {formatRupiah(order.total_idr)}
            </div>

            {order.payment_method === 'qris' && (
              <button
                type="button"
                disabled={simulating}
                onClick={() => void handleSimulateQris()}
                className="mt-5 w-full h-12 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] disabled:opacity-50 text-white text-sm font-semibold transition-colors active:scale-[0.98]"
              >
                {simulating ? 'Memproses pembayaran...' : 'Simulasikan bayar QRIS lunas (demo)'}
              </button>
            )}

            <button
              type="button"
              onClick={() => void loadOrder()}
              className="mt-3.5 inline-flex items-center gap-1.5 text-xs font-medium text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]"
            >
              <RefreshCw className="w-3.5 h-3.5" strokeWidth={1.75} />
              Perbarui status
            </button>
          </section>
        ) : (
          <section className="bg-white rounded-2xl border border-[var(--border-hairline)] shadow-[var(--shadow-sm)] p-6 text-center">
            <span
              className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-lg text-xs font-medium ${
                order.kitchen_status === 'ready'
                  ? 'bg-[var(--status-green-bg)] text-[var(--status-green-ink)]'
                  : 'bg-[var(--brand-soft)] text-[var(--brand)]'
              }`}
            >
              <CheckCircle2 className="w-3.5 h-3.5" strokeWidth={1.75} />
              {order.kitchen_status === 'ready'
                ? 'Pesanan siap diambil'
                : order.kitchen_status === 'completed'
                  ? 'Pesanan selesai'
                  : 'Pembayaran lunas'}
            </span>

            <div className="mt-4 text-xs text-[var(--ink-muted)]">Nomor antrean Anda</div>
            <h1 className="font-mono-num text-5xl font-semibold text-[var(--ink-primary)] mt-1">
              {order.queue_code || order.bill_code}
            </h1>
            <p className="mt-2 text-xs text-[var(--ink-secondary)]">
              {order.table_label || 'Pesanan bungkus'}
              {order.customer_nickname ? `, a.n. ${order.customer_nickname}` : ''} · Dibayar{' '}
              {formatTimeWib(order.paid_at)}
            </p>

            {/* Linear 4-step status tracker */}
            <div className="mt-6 grid grid-cols-4 gap-2 pt-5 receipt-divider">
              {STEPS.map((st, idx) => {
                const Icon = st.icon;
                const done = idx <= currentStep;
                const active = idx === currentStep;
                return (
                  <div key={st.key} className="flex flex-col items-center gap-1.5">
                    <div
                      className={`w-9 h-9 rounded-xl flex items-center justify-center transition-colors ${
                        active
                          ? 'bg-[var(--brand)] text-white'
                          : done
                            ? 'bg-[var(--brand-soft)] text-[var(--brand)]'
                            : 'bg-[var(--bg-subtle)] text-[var(--ink-muted)]'
                      }`}
                    >
                      <Icon className="w-4 h-4" strokeWidth={1.6} />
                    </div>
                    <span
                      className={`text-[11px] font-medium leading-tight ${
                        done ? 'text-[var(--ink-primary)]' : 'text-[var(--ink-muted)]'
                      }`}
                    >
                      {st.label}
                    </span>
                  </div>
                );
              })}
            </div>
          </section>
        )}

        {/* Thermal-style Digital Receipt */}
        <section className="bg-white rounded-2xl border border-[var(--border-hairline)] p-5">
          <div className="flex items-center justify-between pb-3 border-b border-[var(--border-hairline)]">
            <div className="flex items-center gap-2 text-sm font-semibold text-[var(--ink-primary)]">
              <Receipt className="w-4 h-4 text-[var(--ink-muted)]" strokeWidth={1.6} />
              Rincian pesanan
            </div>
            <span className="font-mono-num text-xs text-[var(--ink-muted)]">
              #{order.bill_code}
            </span>
          </div>

          <div className="py-3.5 space-y-2.5">
            {order.items.map((it) => (
              <div key={it.id} className="flex items-start justify-between gap-2 text-sm">
                <div>
                  <div className="font-medium text-[var(--ink-primary)]">
                    <span className="font-mono-num mr-1.5 text-[var(--ink-secondary)]">
                      {it.quantity}x
                    </span>
                    {it.item_name}
                  </div>
                  {Array.isArray(it.selected_options) && it.selected_options.length > 0 && (
                    <div className="text-xs text-[var(--ink-secondary)] mt-0.5">
                      {it.selected_options.map((o) => o.name).join(', ')}
                    </div>
                  )}
                  {it.item_note && (
                    <div className="text-xs text-[var(--status-amber-ink)] mt-0.5">
                      Catatan: {it.item_note}
                    </div>
                  )}
                </div>
                <span className="font-medium text-[var(--ink-primary)] tabular-nums shrink-0">
                  {formatRupiah(it.line_total_idr)}
                </span>
              </div>
            ))}
          </div>

          <div className="pt-3 receipt-divider space-y-1.5 text-xs">
            <div className="flex justify-between text-[var(--ink-secondary)]">
              <span>Subtotal</span>
              <span className="tabular-nums">{formatRupiah(order.subtotal_idr)}</span>
            </div>
            {order.service_idr > 0 && (
              <div className="flex justify-between text-[var(--ink-secondary)]">
                <span>Biaya layanan</span>
                <span className="tabular-nums">{formatRupiah(order.service_idr)}</span>
              </div>
            )}
            {order.tax_idr > 0 && (
              <div className="flex justify-between text-[var(--ink-secondary)]">
                <span>Pajak</span>
                <span className="tabular-nums">{formatRupiah(order.tax_idr)}</span>
              </div>
            )}
            <div className="flex justify-between pt-2 text-sm font-semibold text-[var(--ink-primary)]">
              <span>Total</span>
              <span className="tabular-nums text-[var(--brand)]">
                {formatRupiah(order.total_idr)}
              </span>
            </div>
          </div>
        </section>

        <div className="flex items-center justify-center gap-6 pt-1 text-xs font-medium">
          <Link to="/o/demo" className="text-[var(--brand)] hover:underline">
            Pesan menu tambahan
          </Link>
          <Link to="/" className="text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]">
            Kembali ke beranda
          </Link>
        </div>
      </div>
    </div>
  );
}
