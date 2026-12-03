import { useCallback, useEffect, useState } from 'react';
import { Download, X } from 'lucide-react';
import { AppShell } from '../components/AppShell';
import { api } from '../lib/api';
import { formatRupiah, formatTimeWib, todayIsoDate } from '../lib/format';
import type { DailyReportResponse, OrderView } from '../types/pos';

export function AdminReportPage() {
  const [date, setDate] = useState(todayIsoDate);
  const [report, setReport] = useState<DailyReportResponse | null>(null);
  const [loading, setLoading] = useState(true);

  const [voidTarget, setVoidTarget] = useState<OrderView | null>(null);
  const [voidReason, setVoidReason] = useState('');
  const [voidBusy, setVoidBusy] = useState(false);

  const loadReport = useCallback(async (targetDate: string) => {
    setLoading(true);
    try {
      const res = await api.getDailyReport(targetDate);
      setReport(res);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadReport(date);
  }, [date, loadReport]);

  function exportCsv() {
    if (!report) return;
    const header = [
      'Waktu',
      'Kode Tagihan',
      'Antrean',
      'Tipe',
      'Meja',
      'Metode',
      'Status Bayar',
      'Status Dapur',
      'Total (IDR)',
    ];
    const rows = report.orders.map((o) => [
      formatTimeWib(o.created_at),
      o.bill_code,
      o.queue_code || '',
      o.order_type,
      o.table_label || 'Bungkus',
      o.payment_method,
      o.payment_status,
      o.kitchen_status,
      String(o.total_idr),
    ]);
    const csv = [header, ...rows]
      .map((cols) => cols.map((v) => `"${String(v).replace(/"/g, '""')}"`).join(','))
      .join('\n');
    const blob = new Blob([`\uFEFF${csv}`], { type: 'text/csv;charset=utf-8;' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `laporan-kantin-${report.date}.csv`;
    a.click();
    URL.revokeObjectURL(url);
  }

  async function submitVoid() {
    if (!voidTarget || voidReason.trim().length < 3) return;
    setVoidBusy(true);
    try {
      await api.voidOrder(voidTarget.id, voidReason.trim());
      setVoidTarget(null);
      setVoidReason('');
      await loadReport(date);
    } finally {
      setVoidBusy(false);
    }
  }

  const qrisShare =
    report && report.total_revenue_idr > 0
      ? Math.round((report.qris_total_idr / report.total_revenue_idr) * 100)
      : 0;

  return (
    <AppShell
      title="Laporan harian"
      subtitle="Omzet lunas, rekonsiliasi laci kasir, dan daftar transaksi"
      headerActions={
        <div className="flex items-center gap-2">
          <input
            type="date"
            value={date}
            onChange={(e) => setDate(e.target.value)}
            className="h-9 px-3 rounded-lg border border-[var(--border-strong)] bg-white text-xs font-mono-num text-[var(--ink-primary)] focus:border-[var(--brand)] focus:outline-none"
          />
          <button
            type="button"
            onClick={exportCsv}
            disabled={!report}
            className="inline-flex items-center gap-1.5 px-3.5 h-9 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium disabled:opacity-50"
          >
            <Download className="w-3.5 h-3.5" strokeWidth={1.6} />
            Unduh CSV
          </button>
        </div>
      }
    >
      {loading || !report ? (
        <div className="p-12 text-center text-xs text-[var(--ink-muted)]">Memuat laporan...</div>
      ) : (
        <div className="space-y-5">
          {/* Stat cards: pure numbers, label, and comparison reference (no decorative icons) */}
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-4">
            <StatCard
              label="Total omzet lunas"
              value={formatRupiah(report.total_revenue_idr)}
              sub={`${report.paid_orders} transaksi lunas`}
              highlight
            />
            <StatCard
              label="Penerimaan tunai"
              value={formatRupiah(report.cash_total_idr)}
              sub={`QRIS ${formatRupiah(report.qris_total_idr)} (${qrisShare}%)`}
            />
            <StatCard
              label="Rata-rata transaksi"
              value={formatRupiah(report.avg_ticket_idr)}
              sub="Per pesanan lunas"
            />
            <StatCard
              label="Pesanan dibatalkan"
              value={String(report.voided_orders)}
              sub="Tercatat di log audit"
            />
          </div>

          <div className="grid grid-cols-1 lg:grid-cols-12 gap-5">
            <section className="lg:col-span-5 bg-white rounded-xl border border-[var(--border-hairline)] p-5">
              <h2 className="text-sm font-semibold text-[var(--ink-primary)] mb-4">
                Rekonsiliasi tunai per kasir
              </h2>
              {report.cash_by_cashier.length === 0 ? (
                <p className="text-xs text-[var(--ink-muted)] py-4">
                  Belum ada pembayaran tunai pada tanggal ini.
                </p>
              ) : (
                <div className="divide-y divide-[var(--border-hairline)]">
                  {report.cash_by_cashier.map((row) => (
                    <div
                      key={row.staff_name}
                      className="py-2.5 flex items-center justify-between text-xs"
                    >
                      <div>
                        <div className="font-medium text-[var(--ink-primary)]">
                          {row.staff_name}
                        </div>
                        <div className="text-[var(--ink-muted)]">
                          {row.cash_orders} transaksi tunai
                        </div>
                      </div>
                      <span className="font-mono-num text-sm font-semibold text-[var(--ink-primary)]">
                        {formatRupiah(row.cash_total_idr)}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </section>

            <section className="lg:col-span-7 bg-white rounded-xl border border-[var(--border-hairline)] p-5">
              <h2 className="text-sm font-semibold text-[var(--ink-primary)] mb-4">
                Menu terlaris
              </h2>
              {report.top_items.length === 0 ? (
                <p className="text-xs text-[var(--ink-muted)] py-4">
                  Belum ada data penjualan menu.
                </p>
              ) : (
                <div className="divide-y divide-[var(--border-hairline)]">
                  {report.top_items.map((item, idx) => (
                    <div
                      key={item.item_name}
                      className="py-2.5 flex items-center justify-between gap-4 text-xs"
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <span className="font-mono-num text-[var(--ink-muted)] w-5">
                          {String(idx + 1).padStart(2, '0')}
                        </span>
                        <span className="font-medium text-[var(--ink-primary)] truncate">
                          {item.item_name}
                        </span>
                      </div>
                      <div className="flex items-center gap-4 tabular-nums shrink-0">
                        <span className="text-[var(--ink-muted)]">{item.qty_sold} porsi</span>
                        <span className="font-semibold text-[var(--ink-primary)] w-24 text-right">
                          {formatRupiah(item.revenue_idr)}
                        </span>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </section>
          </div>

          <section className="bg-white rounded-xl border border-[var(--border-hairline)] overflow-hidden">
            <div className="px-5 py-4 border-b border-[var(--border-hairline)] flex items-center justify-between">
              <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
                Daftar transaksi ({report.orders.length})
              </h2>
            </div>

            {report.orders.length === 0 ? (
              <div className="p-10 text-center text-xs text-[var(--ink-muted)]">
                Belum ada transaksi tercatat pada {report.date}.
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead className="bg-[var(--bg-page)] text-[var(--ink-muted)] border-b border-[var(--border-hairline)]">
                    <tr>
                      <th className="px-4 py-3 font-medium">Waktu</th>
                      <th className="px-4 py-3 font-medium">Tagihan & antrean</th>
                      <th className="px-4 py-3 font-medium">Meja</th>
                      <th className="px-4 py-3 font-medium">Metode</th>
                      <th className="px-4 py-3 font-medium">Status</th>
                      <th className="px-4 py-3 font-medium text-right">Total</th>
                      <th className="px-4 py-3 font-medium text-right">Aksi</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-[var(--border-hairline)]">
                    {report.orders.map((o) => (
                      <tr key={o.id} className="hover:bg-[var(--bg-page)]">
                        <td className="px-4 py-3 font-mono-num text-[var(--ink-secondary)]">
                          {formatTimeWib(o.created_at)}
                        </td>
                        <td className="px-4 py-3">
                          <div className="font-mono-num font-semibold text-[var(--ink-primary)]">
                            {o.bill_code}
                          </div>
                          {o.queue_code && (
                            <div className="text-[11px] font-mono-num text-[var(--ink-muted)]">
                              {o.queue_code}
                            </div>
                          )}
                        </td>
                        <td className="px-4 py-3 text-[var(--ink-secondary)]">
                          {o.table_label || 'Bungkus'}
                        </td>
                        <td className="px-4 py-3 text-[var(--ink-secondary)]">
                          {o.payment_method === 'cash' ? 'Tunai' : 'QRIS'}
                        </td>
                        <td className="px-4 py-3">
                          <span
                            className={`inline-flex px-2 py-0.5 rounded-md text-[11px] font-medium ${
                              o.kitchen_status === 'voided'
                                ? 'bg-[var(--status-red-bg)] text-[var(--status-red-ink)]'
                                : o.payment_status === 'paid'
                                  ? 'bg-[var(--status-green-bg)] text-[var(--status-green-ink)]'
                                  : 'bg-[var(--status-amber-bg)] text-[var(--status-amber-ink)]'
                            }`}
                          >
                            {o.kitchen_status === 'voided'
                              ? 'Dibatalkan'
                              : o.payment_status === 'paid'
                                ? 'Lunas'
                                : 'Belum bayar'}
                          </span>
                        </td>
                        <td className="px-4 py-3 text-right font-mono-num font-semibold text-[var(--ink-primary)]">
                          {formatRupiah(o.total_idr)}
                        </td>
                        <td className="px-4 py-3 text-right">
                          {o.kitchen_status !== 'voided' && (
                            <button
                              type="button"
                              onClick={() => {
                                setVoidTarget(o);
                                setVoidReason('');
                              }}
                              className="text-[var(--status-red-ink)] hover:underline font-medium"
                            >
                              Void
                            </button>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </div>
      )}

      {voidTarget && (
        <div
          role="dialog"
          aria-modal="true"
          className="fixed inset-0 z-50 bg-black/40 flex items-center justify-center p-4"
        >
          <div className="bg-white rounded-2xl max-w-md w-full p-6 shadow-xl">
            <div className="flex items-center justify-between mb-3">
              <h3 className="text-base font-semibold text-[var(--ink-primary)]">
                Batalkan pesanan {voidTarget.bill_code}
              </h3>
              <button
                type="button"
                onClick={() => setVoidTarget(null)}
                aria-label="Tutup modal"
                className="w-8 h-8 rounded-lg hover:bg-[var(--bg-subtle)] text-[var(--ink-secondary)] flex items-center justify-center"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <p className="text-xs text-[var(--ink-secondary)] mb-3 leading-relaxed">
              Pembatalan dicatat di log audit dan mengeluarkan pesanan dari omzet harian.
            </p>
            <input
              type="text"
              value={voidReason}
              onChange={(e) => setVoidReason(e.target.value)}
              placeholder="Alasan pembatalan (min. 3 karakter)"
              className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm focus:border-[var(--status-red-ink)] focus:outline-none"
            />
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setVoidTarget(null)}
                className="px-4 h-9 rounded-lg border border-[var(--border-strong)] text-xs font-medium text-[var(--ink-primary)]"
              >
                Batal
              </button>
              <button
                type="button"
                disabled={voidBusy || voidReason.trim().length < 3}
                onClick={() => void submitVoid()}
                className="px-4 h-9 rounded-lg bg-[#b91c1c] hover:bg-[#991b1b] text-white text-xs font-medium disabled:opacity-50"
              >
                {voidBusy ? 'Memproses...' : 'Konfirmasi void'}
              </button>
            </div>
          </div>
        </div>
      )}
    </AppShell>
  );
}

function StatCard({
  label,
  value,
  sub,
  highlight = false,
}: {
  label: string;
  value: string;
  sub: string;
  highlight?: boolean;
}) {
  return (
    <div className="bg-white rounded-xl border border-[var(--border-hairline)] p-5">
      <div className="text-xs text-[var(--ink-secondary)]">{label}</div>
      <div
        className={`mt-2 text-2xl font-semibold tabular-nums leading-none ${
          highlight ? 'text-[var(--brand)]' : 'text-[var(--ink-primary)]'
        }`}
      >
        {value}
      </div>
      <div className="text-xs text-[var(--ink-muted)] mt-2">{sub}</div>
    </div>
  );
}
