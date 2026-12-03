import { useCallback, useEffect, useRef, useState } from 'react';
import { useParams } from 'react-router-dom';
import { Maximize2, Volume2, VolumeX } from 'lucide-react';
import { api, subscribeEvents } from '../lib/api';
import { announceQueueIndonesian, formatClockNow } from '../lib/format';
import type { TvBoardResponse } from '../types/pos';

export function TvDisplayPage() {
  const { slug = 'demo' } = useParams();
  const [board, setBoard] = useState<TvBoardResponse | null>(null);
  const [connected, setConnected] = useState(true);
  const [soundEnabled, setSoundEnabled] = useState(false);
  const [clock, setClock] = useState(formatClockNow);
  const soundRef = useRef(false);

  useEffect(() => {
    soundRef.current = soundEnabled;
  }, [soundEnabled]);

  const loadBoard = useCallback(async () => {
    try {
      const res = await api.getTvBoard(slug);
      setBoard(res);
    } catch {
      // retry
    }
  }, [slug]);

  useEffect(() => {
    void loadBoard();
    const unsub = subscribeEvents(
      (ev) => {
        if (ev.kind === 'order.ready' || ev.kind === 'order.recalled') {
          void loadBoard();
          if (soundRef.current && ev.queue_code) {
            announceQueueIndonesian(ev.queue_code, ev.table_label);
          }
        } else if (ev.kind.startsWith('order.') || ev.kind === 'resync') {
          void loadBoard();
        }
      },
      (ok) => setConnected(ok)
    );
    const poll = setInterval(() => void loadBoard(), 10_000);
    const tick = setInterval(() => setClock(formatClockNow()), 15_000);
    return () => {
      unsub();
      clearInterval(poll);
      clearInterval(tick);
    };
  }, [loadBoard]);

  function enableSound() {
    setSoundEnabled(true);
    announceQueueIndonesian('A-001');
  }

  function toggleFullscreen() {
    if (!document.fullscreenElement) {
      void document.documentElement.requestFullscreen?.();
    } else {
      void document.exitFullscreen?.();
    }
  }

  const latestReady = board?.ready[0] || null;
  const otherReady = board?.ready.slice(1) || [];

  return (
    <div className="min-h-screen bg-[var(--bg-ops)] text-[var(--ink-primary)] flex flex-col">
      <header className="bg-white border-b border-[var(--border-hairline)] px-6 lg:px-10 h-20 flex items-center justify-between gap-4">
        <div className="flex items-center gap-3.5">
          <span className="w-10 h-10 rounded-xl bg-[var(--brand)] text-white text-sm font-semibold flex items-center justify-center">
            KN
          </span>
          <div>
            <h1 className="text-xl font-semibold text-[var(--ink-primary)] leading-tight">
              {board?.outlet.display_name || 'Kantin Nusantara'}
            </h1>
            <p className="text-xs text-[var(--ink-muted)]">Layar antrean pesanan</p>
          </div>
        </div>

        <div className="flex items-center gap-3">
          <span className="inline-flex items-center gap-1.5 px-3 h-9 rounded-lg border border-[var(--border-hairline)] text-xs text-[var(--ink-secondary)]">
            <span
              className={`w-2 h-2 rounded-full ${connected ? 'bg-[#16a34a]' : 'bg-[#d97706]'}`}
            />
            {connected ? 'Terhubung' : 'Menyambung'}
          </span>

          <button
            type="button"
            onClick={() => (soundEnabled ? setSoundEnabled(false) : enableSound())}
            className={`inline-flex items-center gap-2 px-3.5 h-9 rounded-lg text-xs font-medium border transition-colors ${
              soundEnabled
                ? 'bg-[var(--brand)] text-white border-[var(--brand)]'
                : 'bg-white text-[var(--ink-primary)] border-[var(--border-strong)] hover:bg-[var(--bg-page)]'
            }`}
          >
            {soundEnabled ? (
              <Volume2 className="w-4 h-4" strokeWidth={1.6} />
            ) : (
              <VolumeX className="w-4 h-4" strokeWidth={1.6} />
            )}
            {soundEnabled ? 'Suara aktif' : 'Aktifkan suara'}
          </button>

          <button
            type="button"
            onClick={toggleFullscreen}
            aria-label="Layar penuh"
            className="w-9 h-9 rounded-lg border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-page)] flex items-center justify-center text-[var(--ink-secondary)]"
          >
            <Maximize2 className="w-4 h-4" strokeWidth={1.6} />
          </button>

          <div className="font-mono-num text-2xl font-semibold text-[var(--ink-primary)] pl-3 border-l border-[var(--border-hairline)]">
            {clock}
          </div>
        </div>
      </header>

      <main className="flex-1 p-6 lg:p-10 grid grid-cols-1 lg:grid-cols-12 gap-6">
        <section className="lg:col-span-5 bg-white rounded-2xl border border-[var(--border-hairline)] p-6 lg:p-7 flex flex-col">
          <div className="flex items-center justify-between pb-4 border-b border-[var(--border-hairline)] mb-5">
            <h2 className="text-lg font-semibold text-[var(--ink-primary)]">Sedang disiapkan</h2>
            <span className="font-mono-num text-sm text-[var(--ink-muted)]">
              {board?.preparing.length || 0}
            </span>
          </div>

          {!board || board.preparing.length === 0 ? (
            <div className="flex-1 flex items-center justify-center text-center p-8">
              <p className="text-sm text-[var(--ink-muted)] max-w-xs leading-relaxed">
                Pesanan yang sudah dibayar akan tampil di sini selama sedang disiapkan dapur.
              </p>
            </div>
          ) : (
            <div className="grid grid-cols-2 gap-3 content-start">
              {board.preparing.map((card) => (
                <div
                  key={card.id}
                  className="rounded-xl bg-[var(--bg-page)] border border-[var(--border-hairline)] p-4 text-center"
                >
                  <div className="font-mono-num text-3xl font-semibold text-[var(--ink-primary)]">
                    {card.queue_code}
                  </div>
                  <div className="text-xs text-[var(--ink-secondary)] mt-1">
                    {card.table_label || 'Bungkus'}
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>

        <section className="lg:col-span-7 bg-white rounded-2xl border border-[var(--brand-border)] p-6 lg:p-8 flex flex-col">
          <div className="flex items-center justify-between pb-4 border-b border-[var(--border-hairline)] mb-6">
            <h2 className="text-xl font-semibold text-[var(--brand)]">Siap diambil</h2>
            <span className="font-mono-num text-sm text-[var(--brand)]">
              {board?.ready.length || 0} pesanan
            </span>
          </div>

          {!latestReady ? (
            <div className="flex-1 flex items-center justify-center rounded-xl border border-dashed border-[var(--border-strong)] p-10 text-center">
              <p className="text-base text-[var(--ink-muted)] max-w-md leading-relaxed">
                Belum ada panggilan. Nomor antrean yang sudah siap akan tampil besar di sini.
              </p>
            </div>
          ) : (
            <div className="space-y-6 flex-1 flex flex-col">
              <div className="rounded-2xl bg-[var(--brand-soft)] border border-[var(--brand-border)] p-8 text-center">
                <div className="text-sm font-medium text-[var(--brand)]">
                  Silakan ambil pesanan Anda
                </div>
                <div className="font-mono-num text-7xl sm:text-8xl font-semibold text-[var(--ink-primary)] mt-2">
                  {latestReady.queue_code}
                </div>
                <div className="mt-3 text-base font-medium text-[var(--brand)]">
                  {latestReady.table_label || 'Pesanan bungkus'}
                </div>
              </div>

              {otherReady.length > 0 && (
                <div className="grid grid-cols-2 sm:grid-cols-3 gap-3">
                  {otherReady.map((card) => (
                    <div
                      key={card.id}
                      className="rounded-xl bg-[var(--bg-page)] border border-[var(--brand-border)] p-4 text-center"
                    >
                      <div className="font-mono-num text-3xl font-semibold text-[var(--ink-primary)]">
                        {card.queue_code}
                      </div>
                      <div className="text-xs text-[var(--brand)] mt-1">
                        {card.table_label || 'Bungkus'}
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </section>
      </main>

      {!soundEnabled && (
        <div className="bg-white border-t border-[var(--border-hairline)] px-6 lg:px-10 py-3 flex flex-wrap items-center justify-between gap-3">
          <p className="text-xs text-[var(--ink-secondary)]">
            Suara panggilan belum aktif. Tekan Aktifkan suara agar pengumuman antrean terdengar di
            speaker TV.
          </p>
          <button
            type="button"
            onClick={enableSound}
            className="px-4 h-9 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium"
          >
            Aktifkan suara
          </button>
        </div>
      )}
    </div>
  );
}
