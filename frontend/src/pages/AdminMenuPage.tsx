import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';
import { Archive, ImagePlus, Pencil, Plus, Search, Upload, X } from 'lucide-react';
import { AppShell } from '../components/AppShell';
import { useAuth } from '../context/AuthContext';
import { api } from '../lib/api';
import { formatRupiah } from '../lib/format';
import { uploadMenuPhoto } from '../lib/supabase';
import type { Category, MenuItemView } from '../types/pos';

export function AdminMenuPage() {
  const { outlet } = useAuth();
  const [categories, setCategories] = useState<Category[]>([]);
  const [items, setItems] = useState<MenuItemView[]>([]);
  const [loading, setLoading] = useState(true);

  const [selectedCat, setSelectedCat] = useState<string>('ALL');
  const [availFilter, setAvailFilter] = useState<'all' | 'avail' | 'out'>('all');
  const [search, setSearch] = useState('');

  const [newCatName, setNewCatName] = useState('');
  const [catBusy, setCatBusy] = useState(false);

  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<MenuItemView | null>(null);
  const [formCatId, setFormCatId] = useState('');
  const [formName, setFormName] = useState('');
  const [formDesc, setFormDesc] = useState('');
  const [formPrice, setFormPrice] = useState('');
  const [formPrep, setFormPrep] = useState('8');
  const [formPhotoUrl, setFormPhotoUrl] = useState('');
  const [uploadingPhoto, setUploadingPhoto] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadCatalog = useCallback(async () => {
    try {
      const res = await api.getAdminCatalog();
      setCategories(res.categories);
      setItems(res.menu_items);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadCatalog();
  }, [loadCatalog]);

  const catNames = useMemo(
    () => Object.fromEntries(categories.map((c) => [c.id, c.name])),
    [categories]
  );

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return items.filter((m) => {
      if (selectedCat !== 'ALL' && m.category_id !== selectedCat) return false;
      if (availFilter === 'avail' && !m.is_available) return false;
      if (availFilter === 'out' && m.is_available) return false;
      if (q && !m.name.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [items, selectedCat, availFilter, search]);

  async function handleAddCategory(e: FormEvent) {
    e.preventDefault();
    if (!newCatName.trim()) return;
    setCatBusy(true);
    try {
      await api.createCategory(newCatName.trim());
      setNewCatName('');
      await loadCatalog();
    } finally {
      setCatBusy(false);
    }
  }

  function openCreateModal() {
    setEditing(null);
    setFormCatId(categories[0]?.id || '');
    setFormName('');
    setFormDesc('');
    setFormPrice('');
    setFormPrep('8');
    setFormPhotoUrl('');
    setError(null);
    setModalOpen(true);
  }

  function openEditModal(item: MenuItemView) {
    setEditing(item);
    setFormCatId(item.category_id);
    setFormName(item.name);
    setFormDesc(item.description);
    setFormPrice(String(item.price_idr));
    setFormPrep(String(item.prep_minutes));
    setFormPhotoUrl(item.photo_url || '');
    setError(null);
    setModalOpen(true);
  }

  async function handlePhotoUpload(file: File | undefined) {
    if (!file || !outlet) return;
    setUploadingPhoto(true);
    setError(null);
    try {
      const url = await uploadMenuPhoto(file, outlet.id);
      setFormPhotoUrl(url);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal mengunggah foto.');
    } finally {
      setUploadingPhoto(false);
    }
  }

  async function handleSaveMenu(e: FormEvent) {
    e.preventDefault();
    const priceNum = Number(formPrice.replace(/\D/g, ''));
    const prepNum = Number(formPrep) || 8;
    if (!formCatId || !formName.trim() || Number.isNaN(priceNum)) {
      setError('Kategori, nama menu, dan harga wajib diisi.');
      return;
    }

    setSaving(true);
    setError(null);
    try {
      if (editing) {
        await api.updateMenuItem(editing.id, {
          category_id: formCatId,
          name: formName.trim(),
          description: formDesc.trim(),
          price_idr: priceNum,
          prep_minutes: prepNum,
          photo_url: formPhotoUrl.trim() || null,
        });
      } else {
        await api.createMenuItem({
          category_id: formCatId,
          name: formName.trim(),
          description: formDesc.trim(),
          price_idr: priceNum,
          prep_minutes: prepNum,
          photo_url: formPhotoUrl.trim() || null,
        });
      }
      setModalOpen(false);
      await loadCatalog();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal menyimpan menu.');
    } finally {
      setSaving(false);
    }
  }

  async function toggleAvail(item: MenuItemView) {
    await api.updateMenuItem(item.id, { is_available: !item.is_available });
    await loadCatalog();
  }

  async function archiveItem(item: MenuItemView) {
    if (!window.confirm(`Arsipkan menu "${item.name}"? Menu tidak akan tampil di pelanggan.`)) {
      return;
    }
    await api.updateMenuItem(item.id, { is_archived: true });
    await loadCatalog();
  }

  return (
    <AppShell
      title="Menu & katalog"
      subtitle={`${items.length} menu aktif, ${items.filter((i) => !i.is_available).length} habis`}
      headerActions={
        <button
          type="button"
          onClick={openCreateModal}
          className="inline-flex items-center gap-1.5 px-3.5 h-9 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium transition-colors active:scale-[0.98]"
        >
          <Plus className="w-4 h-4" strokeWidth={1.75} />
          Tambah menu
        </button>
      }
    >
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-5 items-start">
        <aside className="lg:col-span-3 bg-white rounded-xl border border-[var(--border-hairline)] p-4 space-y-3">
          <h2 className="text-sm font-semibold text-[var(--ink-primary)]">Kategori</h2>
          <div className="space-y-1">
            <button
              type="button"
              onClick={() => setSelectedCat('ALL')}
              className={`w-full h-9 flex items-center justify-between px-3 rounded-lg text-xs font-medium transition-colors ${
                selectedCat === 'ALL'
                  ? 'bg-[var(--brand-soft)] text-[var(--brand)]'
                  : 'text-[var(--ink-secondary)] hover:bg-[var(--bg-subtle)]'
              }`}
            >
              <span>Semua kategori</span>
              <span className="font-mono-num">{items.length}</span>
            </button>
            {categories.map((cat) => {
              const count = items.filter((i) => i.category_id === cat.id).length;
              return (
                <button
                  key={cat.id}
                  type="button"
                  onClick={() => setSelectedCat(cat.id)}
                  className={`w-full h-9 flex items-center justify-between px-3 rounded-lg text-xs font-medium transition-colors ${
                    selectedCat === cat.id
                      ? 'bg-[var(--brand-soft)] text-[var(--brand)]'
                      : 'text-[var(--ink-secondary)] hover:bg-[var(--bg-subtle)]'
                  }`}
                >
                  <span className="truncate">{cat.name}</span>
                  <span className="font-mono-num">{count}</span>
                </button>
              );
            })}
          </div>

          <form
            onSubmit={handleAddCategory}
            className="pt-3 border-t border-[var(--border-hairline)] flex gap-1.5"
          >
            <input
              type="text"
              value={newCatName}
              onChange={(e) => setNewCatName(e.target.value)}
              placeholder="Kategori baru"
              className="flex-1 min-w-0 h-9 px-3 rounded-lg border border-[var(--border-hairline)] text-xs focus:border-[var(--brand)] focus:outline-none"
            />
            <button
              type="submit"
              disabled={catBusy || !newCatName.trim()}
              aria-label="Tambah kategori"
              className="w-9 h-9 rounded-lg bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[var(--ink-primary)] text-xs font-semibold disabled:opacity-50"
            >
              +
            </button>
          </form>
        </aside>

        <section className="lg:col-span-9 bg-white rounded-xl border border-[var(--border-hairline)] overflow-hidden">
          <div className="p-4 border-b border-[var(--border-hairline)] flex flex-wrap items-center gap-3 justify-between">
            <div className="relative flex-1 min-w-[200px]">
              <Search
                className="w-4 h-4 text-[var(--ink-muted)] absolute left-3 top-1/2 -translate-y-1/2"
                strokeWidth={1.6}
              />
              <input
                type="search"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Cari menu"
                className="w-full h-9 pl-9 pr-3 rounded-lg border border-[var(--border-hairline)] text-sm focus:border-[var(--brand)] focus:outline-none"
              />
            </div>

            <div className="inline-flex p-1 rounded-lg bg-[var(--bg-subtle)]">
              {(
                [
                  ['all', 'Semua'],
                  ['avail', 'Tersedia'],
                  ['out', 'Habis'],
                ] as const
              ).map(([val, label]) => (
                <button
                  key={val}
                  type="button"
                  onClick={() => setAvailFilter(val)}
                  className={`px-3 h-7 rounded-md text-xs font-medium transition-colors ${
                    availFilter === val
                      ? 'bg-white text-[var(--ink-primary)] shadow-[var(--shadow-sm)]'
                      : 'text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]'
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {loading ? (
            <div className="p-8 text-center text-xs text-[var(--ink-muted)]">Memuat katalog...</div>
          ) : filtered.length === 0 ? (
            <div className="p-10 text-center text-xs text-[var(--ink-muted)]">
              Tidak ada menu pada filter ini.
            </div>
          ) : (
            <div className="divide-y divide-[var(--border-hairline)]">
              {filtered.map((item) => (
                <div
                  key={item.id}
                  className="px-4 py-3.5 flex flex-wrap sm:flex-nowrap items-center justify-between gap-3 hover:bg-[var(--bg-page)] transition-colors"
                >
                  <div className="flex items-center gap-3 min-w-0">
                    {item.photo_url ? (
                      <img
                        src={item.photo_url}
                        alt={item.name}
                        width={48}
                        height={48}
                        className="w-12 h-12 rounded-lg object-cover shrink-0 bg-[var(--bg-subtle)]"
                      />
                    ) : (
                      <div className="w-12 h-12 rounded-lg bg-[var(--bg-subtle)] text-[var(--ink-secondary)] text-xs font-semibold flex items-center justify-center shrink-0">
                        {item.name.slice(0, 2).toUpperCase()}
                      </div>
                    )}
                    <div className="min-w-0">
                      <div className="text-sm font-medium text-[var(--ink-primary)] truncate">
                        {item.name}
                      </div>
                      <div className="text-xs text-[var(--ink-muted)] truncate">
                        {catNames[item.category_id] || '-'} · {item.prep_minutes} mnt
                        {item.option_groups.length > 0
                          ? `, ${item.option_groups.length} grup pilihan`
                          : ''}
                      </div>
                    </div>
                  </div>

                  <div className="flex items-center gap-2.5 ml-auto shrink-0">
                    <span className="text-sm font-semibold text-[var(--ink-primary)] tabular-nums">
                      {formatRupiah(item.price_idr)}
                    </span>

                    <button
                      type="button"
                      onClick={() => void toggleAvail(item)}
                      className={`px-3 h-8 rounded-lg text-xs font-medium border transition-colors ${
                        item.is_available
                          ? 'bg-[var(--status-green-bg)] text-[var(--status-green-ink)] border-[var(--status-green-border)]'
                          : 'bg-[var(--status-red-bg)] text-[var(--status-red-ink)] border-[var(--status-red-border)]'
                      }`}
                    >
                      {item.is_available ? 'Tersedia' : 'Habis'}
                    </button>

                    <button
                      type="button"
                      onClick={() => openEditModal(item)}
                      aria-label={`Ubah ${item.name}`}
                      className="w-8 h-8 rounded-lg border border-[var(--border-hairline)] bg-white hover:bg-[var(--bg-subtle)] text-[var(--ink-secondary)] flex items-center justify-center"
                    >
                      <Pencil className="w-3.5 h-3.5" strokeWidth={1.6} />
                    </button>

                    <button
                      type="button"
                      onClick={() => void archiveItem(item)}
                      aria-label={`Arsipkan ${item.name}`}
                      className="w-8 h-8 rounded-lg border border-[var(--border-hairline)] bg-white hover:bg-[var(--status-red-bg)] text-[var(--ink-muted)] hover:text-[var(--status-red-ink)] flex items-center justify-center"
                    >
                      <Archive className="w-3.5 h-3.5" strokeWidth={1.6} />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>

      {modalOpen && (
        <div
          role="dialog"
          aria-modal="true"
          className="fixed inset-0 z-50 bg-black/40 flex items-center justify-center p-4"
        >
          <div className="bg-white rounded-2xl max-w-lg w-full overflow-hidden shadow-xl">
            <div className="px-6 py-4 border-b border-[var(--border-hairline)] flex items-center justify-between">
              <h3 className="text-base font-semibold text-[var(--ink-primary)]">
                {editing ? 'Ubah menu' : 'Tambah menu baru'}
              </h3>
              <button
                type="button"
                onClick={() => setModalOpen(false)}
                aria-label="Tutup modal"
                className="w-8 h-8 rounded-lg hover:bg-[var(--bg-subtle)] text-[var(--ink-secondary)] flex items-center justify-center"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <form onSubmit={handleSaveMenu} className="p-6 space-y-4">
              {error && (
                <div className="rounded-lg bg-[var(--status-red-bg)] border border-[var(--status-red-border)] px-3.5 py-2 text-xs text-[var(--status-red-ink)]">
                  {error}
                </div>
              )}

              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5">
                <div>
                  <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                    Kategori
                  </label>
                  <select
                    value={formCatId}
                    onChange={(e) => setFormCatId(e.target.value)}
                    className="w-full h-10 px-3 rounded-lg border border-[var(--border-strong)] text-sm bg-white focus:border-[var(--brand)] focus:outline-none"
                  >
                    {categories.map((c) => (
                      <option key={c.id} value={c.id}>
                        {c.name}
                      </option>
                    ))}
                  </select>
                </div>

                <div>
                  <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                    Harga (Rp)
                  </label>
                  <input
                    type="number"
                    min={0}
                    required
                    value={formPrice}
                    onChange={(e) => setFormPrice(e.target.value)}
                    placeholder="18000"
                    className="w-full h-10 px-3 rounded-lg border border-[var(--border-strong)] text-sm tabular-nums focus:border-[var(--brand)] focus:outline-none"
                  />
                </div>
              </div>

              <div>
                <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                  Nama menu
                </label>
                <input
                  type="text"
                  required
                  value={formName}
                  onChange={(e) => setFormName(e.target.value)}
                  placeholder="Nasi Ayam Bakar Madu"
                  className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm focus:border-[var(--brand)] focus:outline-none"
                />
              </div>

              <div>
                <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                  Deskripsi singkat
                </label>
                <input
                  type="text"
                  value={formDesc}
                  onChange={(e) => setFormDesc(e.target.value)}
                  placeholder="Ayam bakar madu dengan lalapan dan sambal terasi"
                  className="w-full h-10 px-3.5 rounded-lg border border-[var(--border-strong)] text-sm focus:border-[var(--brand)] focus:outline-none"
                />
              </div>

              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3.5 items-end">
                <div>
                  <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                    Estimasi masak (menit)
                  </label>
                  <input
                    type="number"
                    min={1}
                    max={120}
                    value={formPrep}
                    onChange={(e) => setFormPrep(e.target.value)}
                    className="w-full h-10 px-3 rounded-lg border border-[var(--border-strong)] text-sm tabular-nums focus:border-[var(--brand)] focus:outline-none"
                  />
                </div>

                <div>
                  <label className="block text-xs font-medium text-[var(--ink-secondary)] mb-1">
                    Foto menu (Supabase Storage)
                  </label>
                  <label className="w-full h-10 inline-flex items-center justify-center gap-2 px-3 rounded-lg border border-dashed border-[var(--border-strong)] bg-[var(--bg-page)] hover:bg-[var(--bg-subtle)] text-xs font-medium text-[var(--ink-primary)] cursor-pointer">
                    {uploadingPhoto ? (
                      <Upload className="w-4 h-4" strokeWidth={1.6} />
                    ) : (
                      <ImagePlus className="w-4 h-4" strokeWidth={1.6} />
                    )}
                    <span>{uploadingPhoto ? 'Mengunggah...' : 'Unggah foto'}</span>
                    <input
                      type="file"
                      accept="image/jpeg,image/png,image/webp"
                      className="hidden"
                      onChange={(e) => void handlePhotoUpload(e.target.files?.[0])}
                    />
                  </label>
                </div>
              </div>

              {formPhotoUrl && (
                <div className="flex items-center gap-3 p-2.5 rounded-xl bg-[var(--bg-page)] border border-[var(--border-hairline)]">
                  <img
                    src={formPhotoUrl}
                    alt="Pratinjau foto"
                    className="w-12 h-12 rounded-lg object-cover"
                  />
                  <span className="text-xs text-[var(--ink-muted)] truncate flex-1">
                    {formPhotoUrl}
                  </span>
                  <button
                    type="button"
                    onClick={() => setFormPhotoUrl('')}
                    className="text-xs text-[var(--status-red-ink)] font-medium"
                  >
                    Hapus
                  </button>
                </div>
              )}

              <div className="pt-2 flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setModalOpen(false)}
                  className="px-4 h-10 rounded-lg border border-[var(--border-strong)] text-xs font-medium text-[var(--ink-primary)]"
                >
                  Batal
                </button>
                <button
                  type="submit"
                  disabled={saving || uploadingPhoto}
                  className="px-5 h-10 rounded-lg bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-white text-xs font-medium disabled:opacity-50"
                >
                  {saving ? 'Menyimpan...' : 'Simpan menu'}
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </AppShell>
  );
}
