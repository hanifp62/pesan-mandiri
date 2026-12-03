import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { QRCodeSVG } from 'qrcode.react';
import { ExternalLink, Plus, Printer, RefreshCw } from 'lucide-react';
import { AppShell } from '../components/AppShell';
import { useAuth } from '../context/AuthContext';
import { api } from '../lib/api';
import type { DiningTable } from '../types/pos';

export function AdminTablesPage() {
  const { outlet } = useAuth();
  const [tables, setTables] = useState<DiningTable[]>([]);
  const [loading, setLoading] = useState(true);
  const [fromNum, setFromNum] = useState('11');
  const [toNum, setToNum] = useState('20');
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const origin = typeof window !== 'undefined' ? window.location.origin : '';

  const loadTables = useCallback(async () => {
    try {
      const list = await api.getAdminTables();
      setTables(list);
      const maxNum = list.reduce((m, t) => Math.max(m, t.table_number), 0);
      setFromNum(String(maxNum + 1));
      setToNum(String(maxNum + 10));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadTables();
  }, [loadTables]);

  async function handleBulkCreate(e: FormEvent) {
    e.preventDefault();
    const from = Number(fromNum);
    const to = Number(toNum);
    if (!Number.isInteger(from) || !Number.isInteger(to) || from < 1 || to < from) {
      setMessage('Rentang nomor meja harus valid.');
      return;
    }
    setBusy(true);
    setMessage(null);
    try {
      const res = await api.bulkCreateTables(from, to);
      setMessage(`Berhasil menambahkan ${res.created} meja baru beserta kode QR uniknya.`);
      await loadTables();
    } catch (err) {
      setMessage(err instanceof Error ? err.message : 'Gagal membuat meja.');
    } finally {
      setBusy(false);
    }
  }

  async function handleRegenerate(t: DiningTable) {
    if (!window.confirm(`Ganti QR untuk ${t.label}? QR lama tidak bisa dipakai lagi.`)) return;
    await api.regenerateTableQr(t.id);
    await loadTables();
  }

  async function handleToggle(t: DiningTable) {
    await api.toggleTableActive(t.id, !t.is_active);
    await loadTables();
  }

  return (
    <AppShell
      title="Meja & kode QR"
      subtitle={`${tables.length} meja terdaftar dengan satu rute dinamis`}
      headerActions={
        <button
          type="button"
          onClick={() => window.print()}
          className="inline-flex items-center gap-1.5 px-3.5 h-9 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium transition-colors"
        >
          <Printer className="w-4 h-4" strokeWidth={1.6} />
          Cetak semua QR (A4)
        </button>
      }
    >
      <div className="no-print bg-white rounded-xl border border-[var(--border-hairline)] p-5 mb-5">
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div className="max-w-xl">
            <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
              Tambah banyak meja sekaligus (maksimal 50 per klik)
            </h2>
            <p className="text-xs text-[var(--ink-secondary)] mt-1 leading-relaxed">
              Setiap meja otomatis mendapat token unik pada rute <code className="font-mono-num">/q/token-meja</code> sehingga pesanan pelanggan selalu tercatat di meja yang benar.
            </p>
          </div>

          <form onSubmit={handleBulkCreate} className="flex flex-wrap items-end gap-2.5">
            <div>
              <label className="block text-[11px] font-medium text-[var(--ink-muted)] mb-1">
                Dari meja
              </label>
              <input
                type="number"
                min={1}
                value={fromNum}
                onChange={(e) => setFromNum(e.target.value)}
                className="w-24 h-10 px-3 rounded-lg border border-[var(--border-strong)] text-sm font-mono-num focus:border-[var(--brand)] focus:outline-none"
              />
            </div>
            <div>
              <label className="block text-[11px] font-medium text-[var(--ink-muted)] mb-1">
                Sampai meja
              </label>
              <input
                type="number"
                min={1}
                value={toNum}
                onChange={(e) => setToNum(e.target.value)}
                className="w-24 h-10 px-3 rounded-lg border border-[var(--border-strong)] text-sm font-mono-num focus:border-[var(--brand)] focus:outline-none"
              />
            </div>
            <button
              type="submit"
              disabled={busy}
              className="inline-flex items-center gap-1.5 px-4 h-10 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium disabled:opacity-50"
            >
              <Plus className="w-4 h-4" strokeWidth={1.75} />
              {busy ? 'Membuat...' : 'Generate meja'}
            </button>
          </form>
        </div>

        {message && (
          <div className="mt-3 rounded-lg bg-[var(--status-green-bg)] border border-[var(--status-green-border)] px-3.5 py-2 text-xs text-[var(--status-green-ink)]">
            {message}
          </div>
        )}
      </div>

      {loading ? (
        <div className="p-10 text-center text-xs text-[var(--ink-muted)]">Memuat daftar meja...</div>
      ) : (
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-4">
          {outlet && (
            <div className="print-break-avoid bg-white rounded-xl border border-dashed border-[var(--brand-border)] p-5 flex flex-col items-center text-center">
              <span className="text-xs font-medium text-[var(--brand)]">QR Konter / Bungkus</span>
              <div className="text-sm font-semibold text-[var(--ink-primary)] mt-1">
                {outlet.display_name}
              </div>
              <div className="my-4 p-3 rounded-xl bg-white border border-[var(--border-hairline)]">
                <QRCodeSVG value={`${origin}/o/${outlet.slug}`} size={136} level="M" />
              </div>
              <div className="text-xs text-[var(--ink-muted)]">Scan untuk pesan bawa pulang</div>
              <a
                href={`/o/${outlet.slug}`}
                target="_blank"
                rel="noreferrer"
                className="no-print mt-3 inline-flex items-center gap-1 text-xs font-medium text-[var(--brand)] hover:underline"
              >
                Buka tautan bungkus
                <ExternalLink className="w-3.5 h-3.5" strokeWidth={1.6} />
              </a>
            </div>
          )}

          {tables.map((t) => {
            const url = `${origin}/q/${t.qr_token}`;
            return (
              <div
                key={t.id}
                className={`print-break-avoid bg-white rounded-xl border border-[var(--border-hairline)] p-5 flex flex-col items-center text-center ${
                  t.is_active ? '' : 'opacity-55'
                }`}
              >
                <div className="w-full flex items-center justify-between">
                  <span className="text-sm font-semibold text-[var(--ink-primary)]">{t.label}</span>
                  <span
                    className={`no-print text-[11px] font-medium ${
                      t.is_active ? 'text-[var(--brand)]' : 'text-[var(--ink-muted)]'
                    }`}
                  >
                    {t.is_active ? 'Aktif' : 'Nonaktif'}
                  </span>
                </div>

                <div className="my-4 p-3 rounded-xl bg-white border border-[var(--border-hairline)]">
                  <QRCodeSVG value={url} size={136} level="M" />
                </div>

                <div className="text-xs text-[var(--ink-muted)]">
                  {outlet?.display_name} · Scan untuk pesan
                </div>

                <div className="no-print mt-4 pt-3 border-t border-[var(--border-hairline)] w-full flex items-center justify-between gap-2">
                  <a
                    href={`/q/${t.qr_token}`}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 text-xs font-medium text-[var(--brand)] hover:underline"
                  >
                    Pratinjau
                    <ExternalLink className="w-3 h-3" strokeWidth={1.6} />
                  </a>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void handleRegenerate(t)}
                      aria-label={`Ganti QR ${t.label}`}
                      className="w-7 h-7 rounded-lg border border-[var(--border-hairline)] hover:bg-[var(--bg-subtle)] text-[var(--ink-secondary)] flex items-center justify-center"
                    >
                      <RefreshCw className="w-3.5 h-3.5" strokeWidth={1.6} />
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleToggle(t)}
                      className="px-2.5 h-7 rounded-lg border border-[var(--border-hairline)] hover:bg-[var(--bg-subtle)] text-[11px] font-medium text-[var(--ink-primary)]"
                    >
                      {t.is_active ? 'Nonaktifkan' : 'Aktifkan'}
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </AppShell>
  );
}
