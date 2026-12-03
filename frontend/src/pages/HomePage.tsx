import { Link } from 'react-router-dom';
import { useAuth } from '../context/AuthContext';

const WORKFLOW_STEPS = [
  {
    num: '01',
    role: 'Pelanggan (Tanpa login)',
    title: 'Scan QR meja lalu pesan sendiri',
    desc: 'Pelanggan memilih menu dengan foto asli, level pedas atau topping, lalu pilih bayar QRIS atau Tunai di kasir.',
    primaryTo: '/q/meja-demo-05-fdkyht',
    primaryLabel: 'Buka QR Meja 5',
    secondaryTo: '/o/demo',
    secondaryLabel: 'Menu Bungkus',
  },
  {
    num: '02',
    role: 'Kasir (PIN 222222)',
    title: 'Konfirmasi tunai & input bungkus',
    desc: 'Tagihan tunai dari meja muncul langsung di kasir. Setelah uang diterima, nomor antrean terbit otomatis.',
    primaryTo: '/login/staff',
    primaryLabel: 'Masuk sebagai Kasir',
  },
  {
    num: '03',
    role: 'Dapur (PIN 333333)',
    title: 'Siapkan pesanan yang sudah lunas',
    desc: 'Tiket dapur hanya menampilkan menu, jumlah, dan catatan tanpa harga. Satu ketukan untuk menandai siap diambil.',
    primaryTo: '/login/staff',
    primaryLabel: 'Masuk sebagai Dapur',
  },
  {
    num: '04',
    role: 'Monitor TV (Tanpa login)',
    title: 'Panggil nomor antrean dengan suara',
    desc: 'Layar ruang tunggu menampilkan pesanan sedang disiapkan dan siap diambil lengkap dengan pengumuman suara.',
    primaryTo: '/tv/demo',
    primaryLabel: 'Buka Monitor TV',
  },
];

export function HomePage() {
  const { staff } = useAuth();

  return (
    <div className="min-h-screen bg-[var(--bg-page)] text-[var(--ink-primary)]">
      {/* Quiet top bar */}
      <header className="bg-[var(--bg-page)] border-b border-[var(--border-hairline)]">
        <div className="max-w-[1120px] mx-auto px-5 sm:px-8 h-16 flex items-center justify-between gap-4">
          <Link to="/" className="flex items-center gap-2.5">
            <span className="w-7 h-7 rounded-md bg-[var(--brand)] text-white text-xs font-semibold flex items-center justify-center">
              KN
            </span>
            <span className="text-base font-semibold text-[var(--ink-primary)]">
              Kantin Nusantara
            </span>
          </Link>

          <nav className="flex items-center gap-5 text-sm">
            {staff ? (
              <Link
                to={
                  staff.role === 'kitchen'
                    ? '/dapur'
                    : staff.role === 'cashier'
                      ? '/kasir'
                      : '/admin/laporan'
                }
                className="h-9 px-4 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-sm font-medium inline-flex items-center transition-colors"
              >
                Lanjut sebagai {staff.display_name}
              </Link>
            ) : (
              <>
                <Link
                  to="/login/staff"
                  className="text-[var(--ink-secondary)] hover:text-[var(--ink-primary)] font-medium transition-colors"
                >
                  Masuk staf
                </Link>
                <Link
                  to="/login/admin"
                  className="text-[var(--ink-secondary)] hover:text-[var(--ink-primary)] font-medium transition-colors hidden sm:inline"
                >
                  Backoffice pemilik
                </Link>
                <Link
                  to="/q/meja-demo-05-fdkyht"
                  className="h-9 px-4 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-sm font-medium inline-flex items-center transition-colors"
                >
                  Buka menu QR
                </Link>
              </>
            )}
          </nav>
        </div>
      </header>

      <main className="max-w-[1120px] mx-auto px-5 sm:px-8 py-12 sm:py-16 space-y-16 view-enter">
        {/* Asymmetric Split Hero: Plain copy on left, real restaurant dishes on right */}
        <section className="grid grid-cols-1 lg:grid-cols-12 gap-10 lg:gap-12 items-center">
          <div className="lg:col-span-6 space-y-5">
            <h1 className="text-3xl sm:text-5xl font-semibold text-[var(--ink-primary)] tracking-[-0.02em] leading-[1.08]">
              Pesan dari meja, bayar di kasir, pantau antrean dapur
            </h1>
            <p className="text-base text-[var(--ink-secondary)] leading-relaxed max-w-lg">
              Satu sistem POS untuk operasional Kantin Nusantara. Pelanggan memesan langsung lewat
              QR meja tanpa login, kasir memverifikasi pembayaran tunai atau QRIS, dapur menyiapkan
              tiket pesanan, dan monitor TV memanggil nomor antrean.
            </p>
            <div className="flex flex-wrap items-center gap-3 pt-1">
              <Link
                to="/q/meja-demo-05-fdkyht"
                className="h-11 px-5 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-sm font-medium inline-flex items-center transition-colors active:scale-[0.98]"
              >
                Coba pesan dari Meja 5
              </Link>
              <Link
                to="/o/demo"
                className="h-11 px-5 rounded-xl border border-[var(--border-strong)] bg-white hover:bg-[var(--bg-subtle)] text-[var(--ink-primary)] text-sm font-medium inline-flex items-center transition-colors"
              >
                Buka menu bungkus
              </Link>
            </div>
          </div>

          {/* Real Dish Photography Composition */}
          <div className="lg:col-span-6 grid grid-cols-12 gap-3">
            <div className="col-span-7 aspect-[4/4.2] rounded-2xl overflow-hidden bg-[var(--bg-subtle)] border border-[var(--border-hairline)]">
              <img
                src="/images/menu/nasi-ayam-geprek.jpg"
                alt="Nasi Ayam Geprek Kantin Nusantara"
                fetchPriority="high"
                className="w-full h-full object-cover"
              />
            </div>
            <div className="col-span-5 grid grid-rows-2 gap-3">
              <div className="rounded-2xl overflow-hidden bg-[var(--bg-subtle)] border border-[var(--border-hairline)]">
                <img
                  src="/images/menu/mie-goreng-pedas.jpg"
                  alt="Mie Goreng Pedas Kantin Nusantara"
                  className="w-full h-full object-cover"
                />
              </div>
              <div className="rounded-2xl overflow-hidden bg-[var(--bg-subtle)] border border-[var(--border-hairline)]">
                <img
                  src="/images/menu/es-teh-manis.jpg"
                  alt="Es Teh Manis Kantin Nusantara"
                  className="w-full h-full object-cover"
                />
              </div>
            </div>
          </div>
        </section>

        {/* Clear End-to-End 4-Stage Workflow */}
        <section className="pt-10 border-t border-[var(--border-hairline)] space-y-6">
          <div className="max-w-xl">
            <h2 className="text-xl sm:text-2xl font-semibold text-[var(--ink-primary)]">
              Alur kerja dari pelanggan sampai pesanan diambil
            </h2>
            <p className="text-sm text-[var(--ink-secondary)] mt-1.5">
              Buka tiap tahap di tab berbeda untuk mencoba perjalanan satu pesanan secara langsung.
            </p>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
            {WORKFLOW_STEPS.map((st) => (
              <div
                key={st.num}
                className="bg-white rounded-2xl border border-[var(--border-hairline)] p-5 flex flex-col justify-between gap-5"
              >
                <div className="space-y-2.5">
                  <div className="flex items-center justify-between text-xs">
                    <span className="font-mono-num font-semibold text-[var(--brand)]">
                      {st.num}
                    </span>
                    <span className="text-[var(--ink-muted)]">{st.role}</span>
                  </div>
                  <h3 className="text-base font-semibold text-[var(--ink-primary)] leading-snug">
                    {st.title}
                  </h3>
                  <p className="text-sm text-[var(--ink-secondary)] leading-relaxed">{st.desc}</p>
                </div>

                <div className="flex flex-wrap items-center gap-3 pt-3 border-t border-[var(--border-hairline)] text-xs font-medium">
                  <Link
                    to={st.primaryTo}
                    className="text-[var(--brand)] hover:underline font-semibold"
                  >
                    {st.primaryLabel}
                  </Link>
                  {st.secondaryTo && (
                    <Link
                      to={st.secondaryTo}
                      className="text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]"
                    >
                      {st.secondaryLabel}
                    </Link>
                  )}
                </div>
              </div>
            ))}
          </div>
        </section>

        {/* Owner Backoffice Strip */}
        <section className="bg-white rounded-2xl border border-[var(--border-hairline)] p-6 sm:p-8 flex flex-col sm:flex-row sm:items-center justify-between gap-6">
          <div className="space-y-1.5 max-w-xl">
            <h2 className="text-lg font-semibold text-[var(--ink-primary)]">
              Backoffice Pemilik & Manajemen Outlet
            </h2>
            <p className="text-sm text-[var(--ink-secondary)] leading-relaxed">
              Masuk memakai email dan kata sandi untuk mengatur katalog menu, membuat QR puluhan
              meja sekaligus, memantau omzet harian, serta menambah staf kasir dan dapur.
            </p>
          </div>
          <Link
            to="/login/admin"
            className="h-11 px-5 rounded-xl border border-[var(--border-strong)] bg-[var(--bg-page)] hover:bg-[var(--bg-hover)] text-sm font-medium text-[var(--ink-primary)] inline-flex items-center justify-center shrink-0 transition-colors"
          >
            Masuk backoffice pemilik
          </Link>
        </section>
      </main>
    </div>
  );
}
