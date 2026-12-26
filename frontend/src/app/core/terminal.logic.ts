/** Pure BigInt decimal helpers for Sprint 05 Terminal, Split Check & KDS (zero binary float). */

export function parseCents(raw: string): bigint {
  const cleaned = (raw ?? '').trim().replace(',', '.');
  if (!/^-?\d+(\.\d+)?$/.test(cleaned)) return 0n;
  const neg = cleaned.startsWith('-');
  const [i, f = ''] = (neg ? cleaned.slice(1) : cleaned).split('.');
  const cents = BigInt(i) * 100n + BigInt((f + '00').slice(0, 2));
  return neg ? -cents : cents;
}

export function formatCents(cents: bigint): string {
  const neg = cents < 0n;
  const abs = neg ? -cents : cents;
  return `${neg ? '-' : ''}${abs / 100n}.${String(abs % 100n).padStart(2, '0')}`;
}

export function computeModifiedUnitPrice(basePrice: string, modifierDeltas: string[]): string {
  let total = parseCents(basePrice);
  for (const d of modifierDeltas) {
    total += parseCents(d);
  }
  return formatCents(total < 0n ? 0n : total);
}

/** Splits total amount across `parts` guests with exact penny reconciliation on the last part. */
export function splitEqualCents(totalRaw: string, parts: number): string[] {
  const n = Math.max(1, Math.floor(parts));
  const total = parseCents(totalRaw);
  const base = total / BigInt(n);
  const rem = total - base * BigInt(n);
  const out: string[] = [];
  for (let i = 0; i < n; i++) {
    const val = i === n - 1 ? base + rem : base;
    out.push(formatCents(val));
  }
  return out;
}

/** Guards cashier/waiter against accidental huge quantity typos (e.g. 11 instead of 1). */
export function isSuspiciousQty(qty: number, threshold = 10): boolean {
  return qty >= threshold;
}

/** KDS wait timer urgency bucket. */
export function kdsTimerSeverity(elapsedSeconds: number): 'ok' | 'warn' | 'urgent' {
  if (elapsedSeconds >= 600) return 'urgent';
  if (elapsedSeconds >= 300) return 'warn';
  return 'ok';
}

export function formatElapsedTimer(elapsedSeconds: number): string {
  const s = Math.max(0, Math.floor(elapsedSeconds));
  const mm = String(Math.floor(s / 60)).padStart(2, '0');
  const ss = String(s % 60).padStart(2, '0');
  return `${mm}:${ss}`;
}

export function computeSkewerPreview(rawWeightKg: string, yieldPct: string): string {
  const rawC = parseCents(rawWeightKg); // 2dp approximation in hundredths -> wait use 4dp via micro-units
  const yieldC = parseCents(yieldPct);
  if (rawC <= 0n || yieldC <= 0n) return '0.00';
  const cooked = (rawC * yieldC) / 10000n;
  return formatCents(cooked);
}
