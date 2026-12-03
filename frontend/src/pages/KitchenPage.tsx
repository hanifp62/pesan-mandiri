import { useCallback, useEffect, useState, type ReactNode } from 'react';
import { BellRing, Check, Clock, History, Play, RotateCcw, SlidersHorizontal, X } from 'lucide-react';
import { AppShell } from '../components/AppShell';
import { api, subscribeEvents } from '../lib/api';
import { formatElapsedMinutes } from '../lib/format';
import type { KitchenBoardResponse, KitchenTicket } from '../types/pos';

export function KitchenPage() {
  const [board, setBoard] = useState<KitchenBoardResponse | null>(null);
  const [connected, setConnected] = useState(true);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [availOpen, setAvailOpen] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);

  const loadBoard = useCallback(async () => {
    try {
      const res = await api.getKitchenBoard();
      setBoard(res);
    } catch {
      // retry on next poll
    }
  }, []);

  useEffect(() => {
    void loadBoard();
    const unsub = subscribeEvents(
      (ev) => {
        if (ev.kind.startsWith('order.') || ev.kind === 'menu.updated' || ev.kind === 'resync') {
          void loadBoard();
        }
      },
      (ok) => setConnected(ok)
    );
    const poll = setInterval(() => void loadBoard(), 8000);
    const tick = setInterval(() => setNowMs(Date.now()), 15_000);
    return () => {
      unsub();
      clearInterval(poll);
      clearInterval(tick);
    };
  }, [loadBoard]);

  async function moveOrder(
    id: string,
    status: 'queued' | 'preparing' | 'ready' | 'completed',
    recall = false
  ) {
    setBusyId(id);
    try {
      await api.transitionKitchenOrder(id, status, recall);
      await loadBoard();
    } finally {
      setBusyId(null);
    }
  }

  async function toggleAvail(itemId: string, nextValue: boolean) {
    await api.toggleMenuAvailability(itemId, nextValue);
    await loadBoard();
  }

  const outOfStockCount = board ? board.availability.filter((a) => !a.is_available).length : 0;

  return (
    <AppShell
      title="Antrean dapur"
      subtitle="Tiket pesanan lunas tanpa tampilan harga"
      connected={connected}
      headerActions={
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setAvailOpen(true)}
            className="inline-flex items-center gap-1.5 px-3 h-8 rounded-lg border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-page)] text-xs font-medium text-[var(--ink-primary)] transition-colors"
          >
            <SlidersHorizontal className="w-3.5 h-3.5 text-[var(--ink-muted)]" strokeWidth={1.6} />
            <span>Ketersediaan{outOfStockCount > 0 ? ` (${outOfStockCount} habis)` : ''}</span>
          </button>
          <button
            type="button"
            onClick={() => setHistoryOpen(true)}
            className="inline-flex items-center gap-1.5 px-3 h-8 rounded-lg border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-page)] text-xs font-medium text-[var(--ink-primary)] transition-colors"
          >
            <History className="w-3.5 h-3.5 text-[var(--ink-muted)]" strokeWidth={1.6} />
            <span className="hidden sm:inline">Baru selesai</span>
          </button>
        </div>
      }
    >
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-4 items-start">
        <KanbanColumn
          title="Antre"
          dotColor="#d97706"
          count={board?.queued.length || 0}
          emptyText="Belum ada pesanan masuk. Pesanan lunas otomatis muncul di sini."
        >
          {board?.queued.map((ticket) => (
            <TicketCard
              key={ticket.id}
              ticket={ticket}
              nowMs={nowMs}
              actions={
                <button
                  type="button"
                  disabled={busyId === ticket.id}
                  onClick={() => void moveOrder(ticket.id, 'preparing')}
                  className="w-full h-10 rounded-lg bg-[var(--ink-primary)] hover:bg-[#292524] text-white text-xs font-medium inline-flex items-center justify-center gap-1.5 transition-colors active:scale-[0.98]"
                >
                  <Play className="w-3.5 h-3.5" strokeWidth={1.75} />
                  Mulai siapkan
                </button>
              }
            />
          ))}
        </KanbanColumn>

        <KanbanColumn
          title="Disiapkan"
          dotColor="#1d4e89"
          count={board?.preparing.length || 0}
          emptyText="Belum ada pesanan yang sedang dimasak."
        >
          {board?.preparing.map((ticket) => (
            <TicketCard
              key={ticket.id}
              ticket={ticket}
              nowMs={nowMs}
              actions={
                <div className="flex gap-2">
                  <button
                    type="button"
                    disabled={busyId === ticket.id}
                    onClick={() => void moveOrder(ticket.id, 'queued')}
                    aria-label="Kembalikan ke Antre"
                    className="w-10 h-10 rounded-lg border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-subtle)] text-[var(--ink-secondary)] flex items-center justify-center"
                  >
                    <RotateCcw className="w-3.5 h-3.5" strokeWidth={1.6} />
                  </button>
                  <button
                    type="button"
                    disabled={busyId === ticket.id}
                    onClick={() => void moveOrder(ticket.id, 'ready')}
                    className="flex-1 h-10 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium inline-flex items-center justify-center gap-1.5 transition-colors active:scale-[0.98]"
                  >
                    <Check className="w-4 h-4" strokeWidth={1.75} />
                    Tandai siap diambil
                  </button>
                </div>
              }
            />
          ))}
        </KanbanColumn>

        <KanbanColumn
          title="Siap diambil"
          dotColor="#185a45"
          count={board?.ready.length || 0}
          emptyText="Belum ada pesanan yang menunggu diambil pelanggan."
        >
          {board?.ready.map((ticket) => (
            <TicketCard
              key={ticket.id}
              ticket={ticket}
              nowMs={nowMs}
              actions={
                <div className="flex gap-2">
                  <button
                    type="button"
                    disabled={busyId === ticket.id}
                    onClick={() => void moveOrder(ticket.id, 'ready', true)}
                    className="px-3 h-10 rounded-lg border border-[var(--status-amber-border)] bg-[var(--status-amber-bg)] text-[var(--status-amber-ink)] text-xs font-medium inline-flex items-center gap-1.5 transition-colors active:scale-[0.98]"
                  >
                    <BellRing className="w-3.5 h-3.5" strokeWidth={1.6} />
                    Panggil TV
                  </button>
                  <button
                    type="button"
                    disabled={busyId === ticket.id}
                    onClick={() => void moveOrder(ticket.id, 'completed')}
                    className="flex-1 h-10 rounded-lg bg-[var(--ink-primary)] hover:bg-[#292524] text-white text-xs font-medium transition-colors active:scale-[0.98]"
                  >
                    Tandai diambil
                  </button>
                </div>
              }
            />
          ))}
        </KanbanColumn>
      </div>

      {availOpen && (
        <div
          role="dialog"
          aria-modal="true"
          className="fixed inset-0 z-50 bg-black/30 flex justify-end"
        >
          <div className="bg-white w-full max-w-md h-full flex flex-col border-l border-[var(--border-hairline)] shadow-xl">
            <div className="px-5 py-4 border-b border-[var(--border-hairline)] flex items-center justify-between">
              <div>
                <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
                  Atur ketersediaan menu
                </h2>
                <p className="text-xs text-[var(--ink-muted)]">
                  Langsung memperbarui menu QR pelanggan
                </p>
              </div>
              <button
                type="button"
                onClick={() => setAvailOpen(false)}
                aria-label="Tutup panel"
                className="w-8 h-8 rounded-lg hover:bg-[var(--bg-subtle)] flex items-center justify-center text-[var(--ink-secondary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <div className="flex-1 overflow-y-auto divide-y divide-[var(--border-hairline)] px-5">
              {board?.availability.map((item) => (
                <div key={item.id} className="py-3 flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <div className="text-sm font-medium text-[var(--ink-primary)] truncate">
                      {item.name}
                    </div>
                    <div className="text-xs text-[var(--ink-muted)]">{item.category_name}</div>
                  </div>
                  <button
                    type="button"
                    onClick={() => void toggleAvail(item.id, !item.is_available)}
                    className={`px-3 h-8 rounded-lg text-xs font-medium border transition-colors ${
                      item.is_available
                        ? 'bg-[var(--status-green-bg)] text-[var(--status-green-ink)] border-[var(--status-green-border)]'
                        : 'bg-[var(--status-red-bg)] text-[var(--status-red-ink)] border-[var(--status-red-border)]'
                    }`}
                  >
                    {item.is_available ? 'Tersedia' : 'Habis'}
                  </button>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}

      {historyOpen && (
        <div
          role="dialog"
          aria-modal="true"
          className="fixed inset-0 z-50 bg-black/30 flex justify-end"
        >
          <div className="bg-white w-full max-w-md h-full flex flex-col border-l border-[var(--border-hairline)] shadow-xl">
            <div className="px-5 py-4 border-b border-[var(--border-hairline)] flex items-center justify-between">
              <div>
                <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
                  Baru selesai (2 jam terakhir)
                </h2>
                <p className="text-xs text-[var(--ink-muted)]">
                  Kembalikan ke Siap diambil bila perlu
                </p>
              </div>
              <button
                type="button"
                onClick={() => setHistoryOpen(false)}
                aria-label="Tutup panel"
                className="w-8 h-8 rounded-lg hover:bg-[var(--bg-subtle)] flex items-center justify-center text-[var(--ink-secondary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <div className="flex-1 overflow-y-auto p-5 space-y-2.5">
              {board?.recently_completed.length === 0 ? (
                <div className="py-12 text-center text-xs text-[var(--ink-muted)]">
                  Belum ada pesanan selesai dalam 2 jam terakhir.
                </div>
              ) : (
                board?.recently_completed.map((t) => (
                  <div
                    key={t.id}
                    className="rounded-xl border border-[var(--border-hairline)] p-3.5 bg-[var(--bg-page)] flex items-center justify-between gap-3"
                  >
                    <div>
                      <div className="font-mono-num text-base font-semibold text-[var(--ink-primary)]">
                        {t.queue_code}
                      </div>
                      <div className="text-xs text-[var(--ink-muted)]">
                        {t.table_label || 'Bungkus'} · {t.items.length} jenis menu
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => void moveOrder(t.id, 'ready')}
                      className="px-3 h-8 rounded-lg bg-white border border-[var(--border-hairline)] text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--bg-subtle)]"
                    >
                      Kembalikan
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      )}
    </AppShell>
  );
}

function KanbanColumn({
  title,
  dotColor,
  count,
  emptyText,
  children,
}: {
  title: string;
  dotColor: string;
  count: number;
  emptyText: string;
  children: ReactNode;
}) {
  return (
    <section className="bg-[var(--bg-subtle)]/75 rounded-2xl border border-[var(--border-hairline)] p-3.5 min-h-[260px]">
      <div className="flex items-center justify-between mb-3 px-1">
        <div className="flex items-center gap-2">
          <span className="w-2 h-2 rounded-full" style={{ backgroundColor: dotColor }} />
          <h2 className="text-sm font-semibold text-[var(--ink-primary)]">{title}</h2>
        </div>
        <span className="font-mono-num text-xs text-[var(--ink-secondary)]">{count}</span>
      </div>
      {count === 0 ? (
        <div className="bg-white rounded-xl border border-[var(--border-hairline)] p-6 text-center text-xs text-[var(--ink-muted)] leading-relaxed">
          {emptyText}
        </div>
      ) : (
        <div className="space-y-3">{children}</div>
      )}
    </section>
  );
}

function TicketCard({
  ticket,
  nowMs,
  actions,
}: {
  ticket: KitchenTicket;
  nowMs: number;
  actions: ReactNode;
}) {
  return (
    <article className="bg-white rounded-xl border border-[var(--border-hairline)] p-4 space-y-3 shadow-[var(--shadow-sm)]">
      <div className="flex items-start justify-between gap-2">
        <div>
          <div className="font-mono-num text-xl font-semibold text-[var(--ink-primary)] leading-none">
            {ticket.queue_code}
          </div>
          <div className="mt-1 text-xs text-[var(--ink-secondary)]">
            {ticket.table_label || 'Bungkus'}
            {ticket.customer_nickname ? ` · ${ticket.customer_nickname}` : ''}
          </div>
        </div>
        <span className="inline-flex items-center gap-1 px-2 py-1 rounded-md bg-[var(--bg-subtle)] text-[var(--ink-secondary)] text-[11px] font-mono-num">
          <Clock className="w-3 h-3" strokeWidth={1.6} />
          {formatElapsedMinutes(ticket.paid_at, nowMs)}
        </span>
      </div>

      <ul className="space-y-2 pt-3 receipt-divider">
        {ticket.items.map((it, idx) => (
          <li key={idx} className="text-sm">
            <div className="font-medium text-[var(--ink-primary)]">
              <span className="inline-block min-w-[26px] font-mono-num font-semibold text-[var(--brand)]">
                {it.quantity}x
              </span>
              {it.item_name}
            </div>
            {Array.isArray(it.selected_options) && it.selected_options.length > 0 && (
              <div className="pl-6 text-xs text-[var(--ink-secondary)]">
                {it.selected_options.map((o) => o.name).join(', ')}
              </div>
            )}
            {it.item_note && (
              <div className="pl-6 text-xs text-[var(--status-amber-ink)]">
                Catatan: {it.item_note}
              </div>
            )}
          </li>
        ))}
      </ul>

      {ticket.notes && (
        <div className="rounded-lg bg-[var(--status-amber-bg)] px-3 py-2 text-xs text-[var(--status-amber-ink)]">
          Catatan pesanan: {ticket.notes}
        </div>
      )}

      <div className="pt-1">{actions}</div>
    </article>
  );
}
