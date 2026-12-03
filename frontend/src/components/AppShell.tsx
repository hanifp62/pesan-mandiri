import { useEffect, useState, type ReactNode } from 'react';
import { Link, NavLink, useLocation, useNavigate } from 'react-router-dom';
import {
  BarChart3,
  ChefHat,
  CreditCard,
  LogOut,
  Monitor,
  QrCode,
  Settings,
  UtensilsCrossed,
} from 'lucide-react';
import { useAuth } from '../context/AuthContext';
import { formatClockNow, roleLabel } from '../lib/format';

interface AppShellProps {
  title: string;
  subtitle?: string;
  connected?: boolean;
  headerActions?: ReactNode;
  children: ReactNode;
}

interface NavItem {
  to: string;
  label: string;
  icon: typeof CreditCard;
  roles: Array<'owner' | 'manager' | 'cashier' | 'kitchen'>;
}

const NAV_ITEMS: NavItem[] = [
  { to: '/kasir', label: 'Kasir', icon: CreditCard, roles: ['owner', 'manager', 'cashier'] },
  {
    to: '/dapur',
    label: 'Antrean dapur',
    icon: ChefHat,
    roles: ['owner', 'manager', 'cashier', 'kitchen'],
  },
  { to: '/admin/menu', label: 'Menu', icon: UtensilsCrossed, roles: ['owner', 'manager'] },
  { to: '/admin/meja', label: 'Meja & QR', icon: QrCode, roles: ['owner', 'manager'] },
  { to: '/admin/laporan', label: 'Laporan', icon: BarChart3, roles: ['owner', 'manager'] },
  { to: '/admin/pengaturan', label: 'Pengaturan', icon: Settings, roles: ['owner', 'manager'] },
];

export function AppShell({
  title,
  subtitle,
  connected = true,
  headerActions,
  children,
}: AppShellProps) {
  const { staff, outlet, logout } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const [clock, setClock] = useState(formatClockNow);
  const [menuOpen, setMenuOpen] = useState(false);

  useEffect(() => {
    const timer = setInterval(() => setClock(formatClockNow()), 15_000);
    return () => clearInterval(timer);
  }, []);

  const visibleNav = NAV_ITEMS.filter((item) => (staff ? item.roles.includes(staff.role) : false));

  async function handleLogout() {
    await logout();
    navigate('/', { replace: true });
  }

  return (
    <div className="min-h-screen bg-[var(--bg-ops)] text-[var(--ink-primary)] flex flex-col">
      {outlet?.is_demo && (
        <div className="no-print bg-[var(--status-amber-bg)] border-b border-[var(--status-amber-border)] px-6 h-9 text-xs text-[var(--status-amber-ink)] flex items-center justify-between gap-3">
          <span>Mode simulasi aktif: transaksi dan QRIS demo aman untuk uji coba.</span>
          <Link
            to={`/tv/${outlet.slug}`}
            target="_blank"
            className="font-medium hover:underline shrink-0"
          >
            Buka Monitor TV
          </Link>
        </div>
      )}

      <div className="flex flex-1 min-h-0">
        {/* Fixed 240px unified sidebar across all operational & admin views */}
        <aside className="no-print hidden lg:flex lg:flex-col w-[240px] shrink-0 bg-white border-r border-[var(--border-hairline)] px-4 py-5 sticky top-0 h-screen">
          <Link to="/" className="flex items-center gap-2.5 px-2 py-1.5 mb-6 rounded-lg">
            <span className="w-7 h-7 rounded-md bg-[var(--brand)] text-white text-xs font-semibold flex items-center justify-center shrink-0">
              KN
            </span>
            <div className="min-w-0">
              <div className="text-sm font-semibold text-[var(--ink-primary)] truncate leading-tight">
                {outlet?.display_name || 'Kantin Nusantara'}
              </div>
              <div className="text-[11px] text-[var(--ink-muted)] truncate">Sistem kasir</div>
            </div>
          </Link>

          <nav className="flex-1 space-y-1" aria-label="Navigasi utama">
            {visibleNav.map((item) => {
              const Icon = item.icon;
              return (
                <NavLink
                  key={item.to}
                  to={item.to}
                  className={({ isActive }) =>
                    `h-9 flex items-center gap-2.5 px-2.5 rounded-lg text-sm font-medium transition-colors ${
                      isActive
                        ? 'bg-[var(--brand-soft)] text-[var(--brand)]'
                        : 'text-[var(--ink-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--ink-primary)]'
                    }`
                  }
                >
                  <Icon className="w-4 h-4 shrink-0" strokeWidth={1.6} />
                  <span className="truncate">{item.label}</span>
                </NavLink>
              );
            })}
          </nav>

          <div className="pt-4 mt-4 border-t border-[var(--border-hairline)] space-y-1">
            {outlet && (
              <Link
                to={`/tv/${outlet.slug}`}
                target="_blank"
                className="h-9 flex items-center gap-2.5 px-2.5 rounded-lg text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--ink-primary)] transition-colors"
              >
                <Monitor className="w-4 h-4 shrink-0 text-[var(--ink-muted)]" strokeWidth={1.6} />
                <span>Layar Monitor TV</span>
              </Link>
            )}
            <button
              type="button"
              onClick={() => void handleLogout()}
              className="w-full h-9 flex items-center gap-2.5 px-2.5 rounded-lg text-xs font-medium text-[var(--status-red-ink)] hover:bg-[var(--status-red-bg)] transition-colors"
            >
              <LogOut className="w-4 h-4 shrink-0" strokeWidth={1.6} />
              <span>Keluar sesi</span>
            </button>
          </div>
        </aside>

        {/* Main Workspace */}
        <div className="flex-1 flex flex-col min-w-0">
          <header className="no-print sticky top-0 z-20 bg-white border-b border-[var(--border-hairline)] px-4 lg:px-8 h-16 flex items-center justify-between gap-4">
            <div className="min-w-0">
              <h1 className="text-lg font-semibold text-[var(--ink-primary)] truncate leading-tight">
                {title}
              </h1>
              {subtitle && (
                <p className="text-xs text-[var(--ink-muted)] truncate mt-0.5">{subtitle}</p>
              )}
            </div>

            <div className="flex items-center gap-3 shrink-0">
              {headerActions}

              <span className="hidden sm:inline-flex items-center font-mono-num text-xs text-[var(--ink-secondary)] px-2.5 h-8 rounded-lg bg-[var(--bg-subtle)]">
                {clock}
              </span>

              <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-secondary)] px-2.5 h-8 rounded-lg border border-[var(--border-hairline)] bg-white">
                <span
                  className={`w-2 h-2 rounded-full ${
                    connected ? 'bg-[#16a34a]' : 'bg-[#d97706]'
                  }`}
                />
                <span className="hidden sm:inline">{connected ? 'Terhubung' : 'Menyambung'}</span>
              </span>

              <div className="relative">
                <button
                  type="button"
                  onClick={() => setMenuOpen((v) => !v)}
                  className="h-9 flex items-center gap-2 pl-2 pr-3 rounded-lg border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-page)] transition-colors"
                >
                  <span className="w-6 h-6 rounded-md bg-[var(--bg-subtle)] text-[var(--ink-primary)] text-[11px] font-semibold flex items-center justify-center">
                    {(staff?.display_name || 'S').slice(0, 2).toUpperCase()}
                  </span>
                  <div className="hidden md:block text-left leading-tight">
                    <div className="text-xs font-medium text-[var(--ink-primary)] max-w-[116px] truncate">
                      {staff?.display_name}
                    </div>
                  </div>
                </button>

                {menuOpen && (
                  <div
                    className="absolute right-0 mt-1.5 w-52 bg-white rounded-xl shadow-[var(--shadow-md)] border border-[var(--border-hairline)] p-1.5 z-40"
                    onMouseLeave={() => setMenuOpen(false)}
                  >
                    <div className="px-2.5 py-2 border-b border-[var(--border-hairline)] mb-1">
                      <div className="text-xs font-semibold text-[var(--ink-primary)]">
                        {staff?.display_name}
                      </div>
                      <div className="text-[11px] text-[var(--ink-muted)] font-mono-num">
                        {roleLabel(staff?.role || '')} · {staff?.staff_code}
                      </div>
                    </div>
                    <Link
                      to="/"
                      className="block px-2.5 py-2 rounded-lg text-xs text-[var(--ink-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--ink-primary)]"
                    >
                      Kembali ke beranda
                    </Link>
                    <button
                      type="button"
                      onClick={() => void handleLogout()}
                      className="w-full text-left px-2.5 py-2 rounded-lg text-xs text-[var(--status-red-ink)] hover:bg-[var(--status-red-bg)]"
                    >
                      Keluar
                    </button>
                  </div>
                )}
              </div>
            </div>
          </header>

          <main
            key={location.pathname}
            className="flex-1 px-4 lg:px-8 py-6 pb-24 lg:pb-8 view-enter max-w-[1440px] w-full mx-auto"
          >
            {children}
          </main>
        </div>
      </div>

      {/* Mobile Bottom Navigation */}
      <nav
        className="no-print lg:hidden fixed bottom-0 inset-x-0 z-30 bg-white border-t border-[var(--border-hairline)] px-2 py-1.5 flex items-center justify-around"
        aria-label="Navigasi bawah"
      >
        {visibleNav.slice(0, 5).map((item) => {
          const Icon = item.icon;
          return (
            <NavLink
              key={item.to}
              to={item.to}
              className={({ isActive }) =>
                `flex flex-col items-center gap-0.5 px-2.5 py-1.5 rounded-lg text-[11px] font-medium transition-colors ${
                  isActive
                    ? 'text-[var(--brand)] bg-[var(--brand-soft)]'
                    : 'text-[var(--ink-muted)]'
                }`
              }
            >
              <Icon className="w-4 h-4" strokeWidth={1.6} />
              <span className="truncate max-w-[68px]">{item.label}</span>
            </NavLink>
          );
        })}
      </nav>
    </div>
  );
}
