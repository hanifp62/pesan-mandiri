import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { KeyRound, Save, UserPlus } from 'lucide-react';
import { AppShell } from '../components/AppShell';
import { api } from '../lib/api';
import { roleLabel } from '../lib/format';
import type { Outlet, StaffProfile } from '../types/pos';

export function AdminSettingsPage() {
  const [outlet, setOutlet] = useState<Outlet | null>(null);
  const [staffList, setStaffList] = useState<StaffProfile[]>([]);
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  const [name, setName] = useState('');
  const [address, setAddress] = useState('');
  const [phone, setPhone] = useState('');
  const [taxPct, setTaxPct] = useState('0');
  const [servicePct, setServicePct] = useState('0');
  const [acceptingOrders, setAcceptingOrders] = useState(true);

  const [newCode, setNewCode] = useState('');
  const [newName, setNewName] = useState('');
  const [newRole, setNewRole] = useState<'cashier' | 'kitchen' | 'manager'>('cashier');
  const [newPin, setNewPin] = useState('');
  const [staffBusy, setStaffBusy] = useState(false);

  const loadAll = useCallback(async () => {
    const [o, staff] = await Promise.all([api.getSettings(), api.getAdminStaff()]);
    setOutlet(o);
    setName(o.display_name);
    setAddress(o.address);
    setPhone(o.phone);
    setTaxPct(String(o.tax_bps / 100));
    setServicePct(String(o.service_bps / 100));
    setAcceptingOrders(o.accepting_orders);
    setStaffList(staff);
  }, []);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  async function saveOutlet(e: FormEvent) {
    e.preventDefault();
    setSaving(true);
    setNotice(null);
    try {
      const updated = await api.updateSettings({
        display_name: name.trim(),
        address: address.trim(),
        phone: phone.trim(),
        tax_bps: Math.round((Number(taxPct) || 0) * 100),
        service_bps: Math.round((Number(servicePct) || 0) * 100),
        accepting_orders: acceptingOrders,
      });
      setOutlet(updated);
      setNotice('Pengaturan outlet berhasil disimpan.');
    } catch (err) {
      setNotice(err instanceof Error ? err.message : 'Gagal menyimpan pengaturan.');
    } finally {
      setSaving(false);
    }
  }

  async function handleAddStaff(e: FormEvent) {
    e.preventDefault();
    if (!newCode.trim() || !newName.trim() || newPin.trim().length !== 6) {
      setNotice('Kode staf, nama, dan PIN 6 angka wajib diisi.');
      return;
    }
    setStaffBusy(true);
    setNotice(null);
    try {
      await api.createStaff({
        staff_code: newCode.trim().toUpperCase(),
        display_name: newName.trim(),
        role: newRole,
        pin: newPin.trim(),
      });
      setNewCode('');
      setNewName('');
      setNewPin('');
      setNotice('Staf baru berhasil ditambahkan.');
      await loadAll();
    } catch (err) {
      setNotice(err instanceof Error ? err.message : 'Gagal menambah staf.');
    } finally {
      setStaffBusy(false);
    }
  }

  async function handleResetPin(st: StaffProfile) {
    const nextPin = window.prompt(`Masukkan PIN 6 angka baru untuk ${st.display_name}:`);
    if (!nextPin) return;
    if (!/^\d{6}$/.test(nextPin.trim())) {
      window.alert('PIN harus tepat 6 angka.');
      return;
    }
    await api.resetStaffPin(st.id, nextPin.trim());
    setNotice(`PIN untuk ${st.display_name} berhasil diperbarui.`);
  }

  return (
    <AppShell title="Pengaturan" subtitle="Profil outlet, pajak, dan akses PIN kasir atau dapur">
      {notice && (
        <div className="mb-4 rounded-xl bg-[var(--status-green-bg)] border border-[var(--status-green-border)] px-4 py-3 text-xs font-medium text-[var(--status-green-ink)]">
          {notice}
        </div>
      )}

      <div className="grid grid-cols-1 lg:grid-cols-12 gap-5 items-start">
        <form
          onSubmit={saveOutlet}
          className="lg:col-span-6 bg-white rounded-xl border border-[var(--border-hairline)] p-6 space-y-4"
        >
          <h2 className="text-sm font-semibold text-[var(--ink-primary)] pb-3 border-b border-[var(--border-hairline)]">
            Profil outlet
          </h2>

          <div>
            <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
              Nama outlet
            </label>
            <input
              type="text"
              required
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm focus:border-[var(--brand)] focus:outline-none"
            />
          </div>

          <div>
            <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
              Alamat
            </label>
            <input
              type="text"
              value={address}
              onChange={(e) => setAddress(e.target.value)}
              className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm focus:border-[var(--brand)] focus:outline-none"
            />
          </div>

          <div>
            <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
              Nomor telepon
            </label>
            <input
              type="text"
              value={phone}
              onChange={(e) => setPhone(e.target.value)}
              className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm focus:border-[var(--brand)] focus:outline-none"
            />
          </div>

          <div className="grid grid-cols-2 gap-3.5">
            <div>
              <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                Pajak / PB1 (%)
              </label>
              <input
                type="number"
                step="0.5"
                min={0}
                max={25}
                value={taxPct}
                onChange={(e) => setTaxPct(e.target.value)}
                className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm tabular-nums focus:border-[var(--brand)] focus:outline-none"
              />
            </div>
            <div>
              <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                Biaya layanan (%)
              </label>
              <input
                type="number"
                step="0.5"
                min={0}
                max={25}
                value={servicePct}
                onChange={(e) => setServicePct(e.target.value)}
                className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm tabular-nums focus:border-[var(--brand)] focus:outline-none"
              />
            </div>
          </div>

          <label className="flex items-center justify-between p-3.5 rounded-xl bg-[var(--bg-page)] border border-[var(--border-hairline)]">
            <div>
              <div className="text-xs font-medium text-[var(--ink-primary)]">
                Terima pesanan mandiri QR
              </div>
              <div className="text-[11px] text-[var(--ink-muted)] mt-0.5">
                Matikan sementara saat dapur penuh, kasir tetap bisa input pesanan.
              </div>
            </div>
            <input
              type="checkbox"
              checked={acceptingOrders}
              onChange={(e) => setAcceptingOrders(e.target.checked)}
              className="w-4.5 h-4.5 accent-[var(--brand)]"
            />
          </label>

          <button
            type="submit"
            disabled={saving || !outlet}
            className="w-full h-11 rounded-xl bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium inline-flex items-center justify-center gap-2 disabled:opacity-50"
          >
            <Save className="w-4 h-4" strokeWidth={1.6} />
            {saving ? 'Menyimpan...' : 'Simpan pengaturan outlet'}
          </button>
        </form>

        <section className="lg:col-span-6 space-y-5">
          <div className="bg-white rounded-xl border border-[var(--border-hairline)] p-6">
            <h2 className="text-sm font-semibold text-[var(--ink-primary)] pb-3 border-b border-[var(--border-hairline)] mb-3">
              Daftar staf ({staffList.length})
            </h2>

            <div className="divide-y divide-[var(--border-hairline)]">
              {staffList.map((st) => (
                <div key={st.id} className="py-3 flex items-center justify-between gap-3">
                  <div>
                    <div className="text-sm font-medium text-[var(--ink-primary)]">
                      {st.display_name}
                    </div>
                    <div className="text-xs text-[var(--ink-muted)] font-mono-num">
                      {roleLabel(st.role)} · {st.staff_code}
                    </div>
                  </div>

                  {st.role !== 'owner' && (
                    <button
                      type="button"
                      onClick={() => void handleResetPin(st)}
                      className="inline-flex items-center gap-1.5 px-3 h-8 rounded-lg border border-[var(--border-hairline)] hover:bg-[var(--bg-subtle)] text-xs font-medium text-[var(--ink-primary)]"
                    >
                      <KeyRound className="w-3.5 h-3.5 text-[var(--ink-muted)]" strokeWidth={1.6} />
                      Ganti PIN
                    </button>
                  )}
                </div>
              ))}
            </div>
          </div>

          <form
            onSubmit={handleAddStaff}
            className="bg-white rounded-xl border border-[var(--border-hairline)] p-6 space-y-3.5"
          >
            <div className="flex items-center gap-2 text-sm font-semibold text-[var(--ink-primary)]">
              <UserPlus className="w-4 h-4 text-[var(--ink-muted)]" strokeWidth={1.6} />
              Tambah staf kasir atau dapur
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <input
                type="text"
                required
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                placeholder="Nama (mis. Rina Kasir)"
                className="h-10 px-3 rounded-lg border border-[var(--border-strong)] text-xs focus:border-[var(--brand)] focus:outline-none"
              />
              <input
                type="text"
                required
                value={newCode}
                onChange={(e) => setNewCode(e.target.value.toUpperCase())}
                placeholder="Kode staf (mis. KASIR3)"
                className="h-10 px-3 rounded-lg border border-[var(--border-strong)] text-xs font-mono-num uppercase focus:border-[var(--brand)] focus:outline-none"
              />
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <select
                value={newRole}
                onChange={(e) => setNewRole(e.target.value as 'cashier' | 'kitchen' | 'manager')}
                className="h-10 px-3 rounded-lg border border-[var(--border-strong)] text-xs bg-white focus:border-[var(--brand)] focus:outline-none"
              >
                <option value="cashier">Kasir</option>
                <option value="kitchen">Dapur</option>
                <option value="manager">Manajer</option>
              </select>
              <input
                type="password"
                inputMode="numeric"
                maxLength={6}
                required
                value={newPin}
                onChange={(e) => setNewPin(e.target.value.replace(/\D/g, '').slice(0, 6))}
                placeholder="PIN 6 angka"
                className="h-10 px-3 rounded-lg border border-[var(--border-strong)] text-xs font-mono-num focus:border-[var(--brand)] focus:outline-none"
              />
            </div>

            <button
              type="submit"
              disabled={staffBusy}
              className="w-full h-10 rounded-lg bg-[var(--ink-primary)] hover:bg-[#292524] text-white text-xs font-medium disabled:opacity-50"
            >
              {staffBusy ? 'Menambahkan...' : 'Tambah staf & simpan PIN'}
            </button>
          </form>
        </section>
      </div>
    </AppShell>
  );
}
