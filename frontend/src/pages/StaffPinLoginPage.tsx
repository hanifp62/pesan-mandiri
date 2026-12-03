import { useCallback, useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { ArrowLeft, ChefHat, CreditCard, Delete } from 'lucide-react';
import { useAuth } from '../context/AuthContext';
import { api } from '../lib/api';
import { roleLabel } from '../lib/format';
import type { Outlet, PublicStaffCard } from '../types/pos';

export function StaffPinLoginPage() {
  const { loginWithPin } = useAuth();
  const navigate = useNavigate();

  const [outlet, setOutlet] = useState<Outlet | null>(null);
  const [profiles, setProfiles] = useState<PublicStaffCard[]>([]);
  const [selected, setSelected] = useState<PublicStaffCard | null>(null);
  const [pin, setPin] = useState('');
  const [loading, setLoading] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api
      .getPinProfiles('demo')
      .then((res) => {
        setOutlet(res.outlet);
        setProfiles(res.profiles);
        if (res.profiles.length > 0) setSelected(res.profiles[0]);
      })
      .catch((err) => {
        setError(
          err instanceof Error
            ? err.message
            : 'Gagal memuat profil staf. Pastikan server API berjalan.'
        );
      })
      .finally(() => setLoading(false));
  }, []);

  const submitPin = useCallback(
    async (targetProfile: PublicStaffCard, pinCode: string) => {
      if (pinCode.length !== 6) return;
      setSubmitting(true);
      setError(null);
      try {
        const staff = await loginWithPin(targetProfile.staff_code, pinCode, outlet?.slug || 'demo');
        navigate(staff.role === 'kitchen' ? '/dapur' : '/kasir', { replace: true });
      } catch (err) {
        setError(err instanceof Error ? err.message : 'PIN tidak cocok.');
        setPin('');
      } finally {
        setSubmitting(false);
      }
    },
    [loginWithPin, navigate, outlet?.slug]
  );

  const pushDigit = useCallback(
    (d: string) => {
      if (!selected || submitting) return;
      setError(null);
      setPin((prev) => {
        if (prev.length >= 6) return prev;
        const next = prev + d;
        if (next.length === 6) {
          void submitPin(selected, next);
        }
        return next;
      });
    },
    [selected, submitting, submitPin]
  );

  const popDigit = useCallback(() => {
    if (submitting) return;
    setPin((prev) => prev.slice(0, -1));
  }, [submitting]);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key >= '0' && e.key <= '9') {
        pushDigit(e.key);
      } else if (e.key === 'Backspace') {
        popDigit();
      }
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [pushDigit, popDigit]);

  return (
    <div className="min-h-screen bg-[var(--bg-page)] flex flex-col justify-center px-4 py-8">
      <div className="w-full max-w-[760px] mx-auto view-enter">
        <div className="flex items-center justify-between mb-6 text-xs font-medium">
          <Link
            to="/"
            className="inline-flex items-center gap-1.5 text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]"
          >
            <ArrowLeft className="w-3.5 h-3.5" strokeWidth={1.75} />
            Kembali ke beranda
          </Link>
          <Link to="/login/admin" className="text-[var(--brand)] hover:underline">
            Masuk pemilik (Email)
          </Link>
        </div>

        <div className="bg-white rounded-2xl border border-[var(--border-hairline)] shadow-[var(--shadow-sm)] overflow-hidden grid grid-cols-1 md:grid-cols-12">
          {/* Left: Shift Profile Selector */}
          <div className="md:col-span-6 p-6 sm:p-7 border-b md:border-b-0 md:border-r border-[var(--border-hairline)] bg-[var(--bg-ops)]">
            <div className="flex items-center gap-2.5 mb-5">
              <span className="w-8 h-8 rounded-lg bg-[var(--brand)] text-white text-xs font-semibold flex items-center justify-center">
                KN
              </span>
              <div>
                <h1 className="text-base font-semibold text-[var(--ink-primary)] leading-tight">
                  {outlet?.display_name || 'Kantin Nusantara'}
                </h1>
                <p className="text-xs text-[var(--ink-muted)]">Pilih profil untuk mulai shift</p>
              </div>
            </div>

            {loading ? (
              <div className="space-y-2.5">
                {[1, 2, 3].map((i) => (
                  <div key={i} className="h-14 rounded-xl bg-[var(--bg-subtle)]" />
                ))}
              </div>
            ) : (
              <div className="space-y-2">
                {profiles.map((p) => {
                  const isActive = selected?.id === p.id;
                  const isKitchen = p.role === 'kitchen';
                  return (
                    <button
                      key={p.id}
                      type="button"
                      onClick={() => {
                        setSelected(p);
                        setPin('');
                        setError(null);
                      }}
                      className={`w-full flex items-center gap-3 px-3.5 py-3 rounded-xl border text-left transition-colors ${
                        isActive
                          ? 'bg-white border-[var(--brand)]'
                          : 'bg-white border-[var(--border-hairline)] hover:bg-[var(--bg-page)]'
                      }`}
                    >
                      <span className="w-9 h-9 rounded-lg bg-[var(--bg-subtle)] text-[var(--ink-secondary)] flex items-center justify-center shrink-0">
                        {isKitchen ? (
                          <ChefHat className="w-4.5 h-4.5" strokeWidth={1.6} />
                        ) : (
                          <CreditCard className="w-4.5 h-4.5" strokeWidth={1.6} />
                        )}
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="text-sm font-medium text-[var(--ink-primary)] truncate">
                          {p.display_name}
                        </div>
                        <div className="text-xs text-[var(--ink-muted)] font-mono-num">
                          {roleLabel(p.role)} · {p.staff_code}
                        </div>
                      </div>
                      <span
                        className={`w-2 h-2 rounded-full ${
                          isActive ? 'bg-[var(--brand)]' : 'bg-[var(--border-strong)]'
                        }`}
                      />
                    </button>
                  );
                })}
              </div>
            )}

            {outlet?.is_demo && (
              <div className="mt-5 pt-4 border-t border-[var(--border-hairline)] text-xs text-[var(--ink-secondary)] space-y-1">
                <div className="font-medium text-[var(--ink-primary)]">PIN uji coba demo</div>
                <p>
                  Kasir: <span className="font-mono-num font-medium">222222</span> · Dapur:{' '}
                  <span className="font-mono-num font-medium">333333</span>
                </p>
              </div>
            )}
          </div>

          {/* Right: Clean 6-dot PIN Pad */}
          <div className="md:col-span-6 p-6 sm:p-7 flex flex-col justify-center">
            <div className="text-center mb-5">
              <div className="text-xs text-[var(--ink-muted)]">Masukkan PIN 6 angka</div>
              <div className="text-base font-semibold text-[var(--ink-primary)] mt-0.5">
                {selected ? selected.display_name : 'Pilih profil staf'}
              </div>
            </div>

            <div className="flex items-center justify-center gap-3 mb-5" aria-label="Indikator PIN">
              {[0, 1, 2, 3, 4, 5].map((idx) => (
                <span
                  key={idx}
                  className={`w-3 h-3 rounded-full transition-colors ${
                    idx < pin.length ? 'bg-[var(--brand)]' : 'bg-[var(--bg-hover)]'
                  }`}
                />
              ))}
            </div>

            {error && (
              <div className="mb-4 rounded-xl bg-[var(--status-red-bg)] border border-[var(--status-red-border)] px-3 py-2 text-center text-xs text-[var(--status-red-ink)]">
                {error}
              </div>
            )}

            <div className="grid grid-cols-3 gap-2 max-w-[252px] mx-auto w-full">
              {['1', '2', '3', '4', '5', '6', '7', '8', '9'].map((digit) => (
                <button
                  key={digit}
                  type="button"
                  disabled={!selected || submitting}
                  onClick={() => pushDigit(digit)}
                  className="h-13 rounded-xl border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-subtle)] active:scale-[0.97] text-lg font-medium text-[var(--ink-primary)] font-mono-num transition-colors disabled:opacity-50"
                >
                  {digit}
                </button>
              ))}
              <button
                type="button"
                disabled={!selected || submitting}
                onClick={() => setPin('')}
                className="h-13 rounded-xl border border-[var(--border-hairline)] bg-[var(--bg-page)] hover:bg-[var(--bg-subtle)] text-xs font-medium text-[var(--ink-secondary)] transition-colors disabled:opacity-50"
              >
                Ulangi
              </button>
              <button
                type="button"
                disabled={!selected || submitting}
                onClick={() => pushDigit('0')}
                className="h-13 rounded-xl border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-subtle)] active:scale-[0.97] text-lg font-medium text-[var(--ink-primary)] font-mono-num transition-colors disabled:opacity-50"
              >
                0
              </button>
              <button
                type="button"
                disabled={!selected || submitting || pin.length === 0}
                onClick={popDigit}
                aria-label="Hapus satu angka"
                className="h-13 rounded-xl border border-[var(--border-hairline)] bg-[var(--bg-page)] hover:bg-[var(--bg-subtle)] flex items-center justify-center text-[var(--ink-secondary)] transition-colors disabled:opacity-40"
              >
                <Delete className="w-4.5 h-4.5" strokeWidth={1.6} />
              </button>
            </div>

            {outlet?.is_demo && selected && (
              <button
                type="button"
                disabled={submitting}
                onClick={() =>
                  void submitPin(selected, selected.role === 'kitchen' ? '333333' : '222222')
                }
                className="mt-5 mx-auto text-xs font-medium text-[var(--brand)] hover:underline"
              >
                Isi cepat PIN demo ({selected.role === 'kitchen' ? '333333' : '222222'})
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
