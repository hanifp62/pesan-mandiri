export function formatRupiah(amount: number): string {
  const safe = Number.isFinite(amount) ? Math.round(amount) : 0;
  return new Intl.NumberFormat('id-ID', {
    style: 'currency',
    currency: 'IDR',
    maximumFractionDigits: 0,
  })
    .format(safe)
    .replace(/\u00a0/g, '');
}

export function formatTimeWib(iso: string | null | undefined): string {
  if (!iso) return '-';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '-';
  return d.toLocaleTimeString('id-ID', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

export function formatClockNow(): string {
  return new Date().toLocaleTimeString('id-ID', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  });
}

export function formatElapsedMinutes(iso: string | null | undefined, nowMs = Date.now()): string {
  if (!iso) return 'baru saja';
  const start = new Date(iso).getTime();
  if (Number.isNaN(start)) return 'baru saja';
  const diffSec = Math.max(0, Math.floor((nowMs - start) / 1000));
  if (diffSec < 60) return `${diffSec} dtk`;
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `${mins} mnt`;
  const hrs = Math.floor(mins / 60);
  return `${hrs} j ${mins % 60} mnt`;
}

export function roleLabel(role: string): string {
  switch (role) {
    case 'owner':
      return 'Pemilik';
    case 'manager':
      return 'Manajer';
    case 'cashier':
      return 'Kasir';
    case 'kitchen':
      return 'Dapur';
    default:
      return role;
  }
}

export function todayIsoDate(): string {
  const now = new Date();
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, '0');
  const d = String(now.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

export function playChime(): void {
  try {
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const notes = [659.25, 880]; // E5 -> A5 gentle hospitality chime
    notes.forEach((freq, idx) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.setValueAtTime(freq, ctx.currentTime + idx * 0.18);
      gain.gain.setValueAtTime(0.001, ctx.currentTime + idx * 0.18);
      gain.gain.exponentialRampToValueAtTime(0.16, ctx.currentTime + idx * 0.18 + 0.03);
      gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + idx * 0.18 + 0.38);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(ctx.currentTime + idx * 0.18);
      osc.stop(ctx.currentTime + idx * 0.18 + 0.4);
    });
  } catch {
    // Browser autoplay guard or audio unavailable
  }
}

export function announceQueueIndonesian(queueCode: string, tableLabel?: string | null): void {
  playChime();
  if (!('speechSynthesis' in window)) return;
  try {
    window.speechSynthesis.cancel();
    const spokenCode = queueCode.replace('-', ' ').replace(/^([A-Z])\s*0*(\d+)$/, '$1 $2');
    const target = tableLabel ? `, untuk ${tableLabel}` : '';
    const msg = new SpeechSynthesisUtterance(
      `Nomor antrean ${spokenCode}${target}, pesanan Anda sudah siap diambil.`
    );
    msg.lang = 'id-ID';
    msg.rate = 0.95;
    window.speechSynthesis.speak(msg);
  } catch {
    // Speech synthesis unavailable
  }
}
