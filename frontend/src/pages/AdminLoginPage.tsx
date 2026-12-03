import { useState, type FormEvent } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { ArrowLeft, Eye, EyeOff } from 'lucide-react';
import { useAuth } from '../context/AuthContext';

export function AdminLoginPage() {
  const { loginAdminEmail, signUpAdminEmail } = useAuth();
  const navigate = useNavigate();

  const [mode, setMode] = useState<'login' | 'signup'>('login');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [showPassword, setShowPassword] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [info, setInfo] = useState<string | null>(null);

  async function handleSubmit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    setInfo(null);
    if (!email.trim() || password.length < 6) {
      setError('Masukkan email yang valid dan kata sandi minimal 6 karakter.');
      return;
    }

    setSubmitting(true);
    try {
      if (mode === 'login') {
        await loginAdminEmail(email.trim(), password);
        navigate('/admin/laporan', { replace: true });
      } else {
        const res = await signUpAdminEmail(email.trim(), password);
        if (res.needsEmailConfirm) {
          setInfo(
            'Akun pemilik berhasil dibuat. Cek kotak masuk email Anda untuk konfirmasi, atau matikan Confirm email di Supabase Dashboard lalu masuk kembali.'
          );
          setMode('login');
        } else {
          navigate('/admin/laporan', { replace: true });
        }
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal memproses login.');
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="min-h-screen bg-[var(--bg-page)] flex flex-col justify-center px-4 py-10">
      <div className="w-full max-w-[420px] mx-auto view-enter">
        <Link
          to="/"
          className="inline-flex items-center gap-1.5 text-xs font-medium text-[var(--ink-secondary)] hover:text-[var(--ink-primary)] mb-6"
        >
          <ArrowLeft className="w-3.5 h-3.5" strokeWidth={1.75} />
          Kembali ke beranda
        </Link>

        <div className="bg-white rounded-2xl border border-[var(--border-hairline)] shadow-[var(--shadow-sm)] p-6 sm:p-8">
          <div className="flex items-center gap-3 mb-6">
            <span className="w-9 h-9 rounded-lg bg-[var(--brand)] text-white text-xs font-semibold flex items-center justify-center shrink-0">
              KN
            </span>
            <div>
              <h1 className="text-lg font-semibold text-[var(--ink-primary)] leading-tight">
                {mode === 'login' ? 'Masuk backoffice pemilik' : 'Daftar akun pemilik'}
              </h1>
              <p className="text-xs text-[var(--ink-muted)] mt-0.5">Kantin Nusantara</p>
            </div>
          </div>

          <div className="grid grid-cols-2 p-1 rounded-lg bg-[var(--bg-subtle)] mb-6">
            <button
              type="button"
              onClick={() => {
                setMode('login');
                setError(null);
              }}
              className={`h-8 text-xs font-medium rounded-md transition-colors ${
                mode === 'login'
                  ? 'bg-white text-[var(--ink-primary)] shadow-[var(--shadow-sm)]'
                  : 'text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]'
              }`}
            >
              Masuk
            </button>
            <button
              type="button"
              onClick={() => {
                setMode('signup');
                setError(null);
              }}
              className={`h-8 text-xs font-medium rounded-md transition-colors ${
                mode === 'signup'
                  ? 'bg-white text-[var(--ink-primary)] shadow-[var(--shadow-sm)]'
                  : 'text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]'
              }`}
            >
              Daftar pertama kali
            </button>
          </div>

          {error && (
            <div className="mb-4 rounded-xl bg-[var(--status-red-bg)] border border-[var(--status-red-border)] px-3.5 py-2.5 text-xs text-[var(--status-red-ink)]">
              {error}
            </div>
          )}

          {info && (
            <div className="mb-4 rounded-xl bg-[var(--status-green-bg)] border border-[var(--status-green-border)] px-3.5 py-2.5 text-xs text-[var(--status-green-ink)] leading-relaxed">
              {info}
            </div>
          )}

          <form onSubmit={handleSubmit} className="space-y-4">
            <div>
              <label
                htmlFor="admin-email"
                className="block text-xs font-medium text-[var(--ink-secondary)] mb-1.5"
              >
                Alamat email
              </label>
              <input
                id="admin-email"
                type="email"
                required
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="pemilik@kantinnusantara.id"
                className="w-full h-11 px-3.5 rounded-xl border border-[var(--border-strong)] bg-white text-sm text-[var(--ink-primary)] placeholder:text-[var(--ink-muted)] focus:border-[var(--brand)] focus:outline-none"
              />
            </div>

            <div>
              <label
                htmlFor="admin-password"
                className="block text-xs font-medium text-[var(--ink-secondary)] mb-1.5"
              >
                Kata sandi
              </label>
              <div className="relative">
                <input
                  id="admin-password"
                  type={showPassword ? 'text' : 'password'}
                  required
                  minLength={6}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Minimal 6 karakter"
                  className="w-full h-11 pl-3.5 pr-11 rounded-xl border border-[var(--border-strong)] bg-white text-sm text-[var(--ink-primary)] placeholder:text-[var(--ink-muted)] focus:border-[var(--brand)] focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => setShowPassword((v) => !v)}
                  aria-label="Tampilkan kata sandi"
                  className="absolute right-2.5 top-1/2 -translate-y-1/2 w-8 h-8 rounded-lg flex items-center justify-center text-[var(--ink-muted)] hover:text-[var(--ink-primary)]"
                >
                  {showPassword ? (
                    <EyeOff className="w-4 h-4" strokeWidth={1.6} />
                  ) : (
                    <Eye className="w-4 h-4" strokeWidth={1.6} />
                  )}
                </button>
              </div>
            </div>

            <button
              type="submit"
              disabled={submitting}
              className="w-full h-11 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] disabled:opacity-50 text-white text-sm font-medium transition-colors active:scale-[0.98]"
            >
              {submitting
                ? 'Memproses...'
                : mode === 'login'
                  ? 'Masuk ke backoffice'
                  : 'Buat akun pemilik'}
            </button>
          </form>

          {mode === 'signup' && (
            <p className="mt-4 text-xs text-[var(--ink-secondary)] leading-relaxed">
              Email pertama yang mendaftar otomatis terhubung sebagai Pemilik outlet Kantin
              Nusantara dengan akses penuh ke seluruh halaman.
            </p>
          )}

          <div className="mt-6 pt-5 border-t border-[var(--border-hairline)] text-center text-xs text-[var(--ink-secondary)]">
            Staf kasir atau dapur?{' '}
            <Link to="/login/staff" className="font-semibold text-[var(--brand)] hover:underline">
              Masuk dengan PIN cepat
            </Link>
          </div>
        </div>
      </div>
    </div>
  );
}
