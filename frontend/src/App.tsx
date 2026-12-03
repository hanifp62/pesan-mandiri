import type { ReactNode } from 'react';
import { BrowserRouter, Navigate, Route, Routes } from 'react-router-dom';
import { AuthProvider, useAuth } from './context/AuthContext';
import { AdminLoginPage } from './pages/AdminLoginPage';
import { AdminMenuPage } from './pages/AdminMenuPage';
import { AdminReportPage } from './pages/AdminReportPage';
import { AdminSettingsPage } from './pages/AdminSettingsPage';
import { AdminTablesPage } from './pages/AdminTablesPage';
import { CashierPage } from './pages/CashierPage';
import { CustomerMenuPage } from './pages/CustomerMenuPage';
import { CustomerOrderPage } from './pages/CustomerOrderPage';
import { HomePage } from './pages/HomePage';
import { KitchenPage } from './pages/KitchenPage';
import { StaffPinLoginPage } from './pages/StaffPinLoginPage';
import { TvDisplayPage } from './pages/TvDisplayPage';
import type { StaffRole } from './types/pos';

function RequireRole({
  roles,
  fallbackLogin,
  children,
}: {
  roles: StaffRole[];
  fallbackLogin: string;
  children: ReactNode;
}) {
  const { loading, staff } = useAuth();
  if (loading) {
    return (
      <div className="min-h-screen bg-[var(--bg-ops)] flex items-center justify-center">
        <div className="w-8 h-8 rounded-full border-2 border-[var(--border-strong)] border-t-[var(--brand)] animate-spin" />
      </div>
    );
  }
  if (!staff) {
    return <Navigate to={fallbackLogin} replace />;
  }
  if (!roles.includes(staff.role)) {
    const home = staff.role === 'kitchen' ? '/dapur' : staff.role === 'cashier' ? '/kasir' : '/admin/laporan';
    return <Navigate to={home} replace />;
  }
  return <>{children}</>;
}

export function App() {
  return (
    <AuthProvider>
      <BrowserRouter>
        <Routes>
          <Route path="/" element={<HomePage />} />

          {/* Pelanggan QR & Bungkus (Tanpa Login) */}
          <Route path="/q/:qrToken" element={<CustomerMenuPage mode="table" />} />
          <Route path="/o/:slug" element={<CustomerMenuPage mode="counter" />} />
          <Route path="/pesanan/:trackingToken" element={<CustomerOrderPage />} />

          {/* Monitor TV Antrean 100% Light Mode (Tanpa Login) */}
          <Route path="/tv/:slug" element={<TvDisplayPage />} />

          {/* Login Hybrid */}
          <Route path="/login/admin" element={<AdminLoginPage />} />
          <Route path="/login/staff" element={<StaffPinLoginPage />} />

          {/* Operasional Kasir & Dapur */}
          <Route
            path="/kasir"
            element={
              <RequireRole roles={['owner', 'manager', 'cashier']} fallbackLogin="/login/staff">
                <CashierPage />
              </RequireRole>
            }
          />
          <Route
            path="/dapur"
            element={
              <RequireRole
                roles={['owner', 'manager', 'cashier', 'kitchen']}
                fallbackLogin="/login/staff"
              >
                <KitchenPage />
              </RequireRole>
            }
          />

          {/* Backoffice Pemilik / Admin */}
          <Route
            path="/admin/menu"
            element={
              <RequireRole roles={['owner', 'manager']} fallbackLogin="/login/admin">
                <AdminMenuPage />
              </RequireRole>
            }
          />
          <Route
            path="/admin/meja"
            element={
              <RequireRole roles={['owner', 'manager']} fallbackLogin="/login/admin">
                <AdminTablesPage />
              </RequireRole>
            }
          />
          <Route
            path="/admin/laporan"
            element={
              <RequireRole roles={['owner', 'manager']} fallbackLogin="/login/admin">
                <AdminReportPage />
              </RequireRole>
            }
          />
          <Route
            path="/admin/pengaturan"
            element={
              <RequireRole roles={['owner', 'manager']} fallbackLogin="/login/admin">
                <AdminSettingsPage />
              </RequireRole>
            }
          />

          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </BrowserRouter>
    </AuthProvider>
  );
}

export default App;
