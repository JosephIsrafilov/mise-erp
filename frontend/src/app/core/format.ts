export type LangCode = 'ru' | 'az' | 'en';

const DECIMAL_SCALE = 10_000n;

function toDecimalString(raw: string | number | null | undefined): string | null {
  if (raw === null || raw === undefined) return null;
  const s = String(raw).trim().replace(',', '.');
  if (!s || !/^-?\d+(\.\d+)?$/.test(s)) return null;
  return s;
}

function parseScaled4(raw: string | number | null | undefined): bigint | null {
  const s = toDecimalString(raw);
  if (!s) return null;
  const neg = s.startsWith('-');
  const abs = neg ? s.slice(1) : s;
  const [intPart, fracRaw = ''] = abs.split('.');
  const frac4 = (fracRaw + '0000').slice(0, 4);
  const val = BigInt(intPart) * DECIMAL_SCALE + BigInt(frac4);
  return neg ? -val : val;
}

function formatScaled4(val: bigint, decimals: number): string {
  const neg = val < 0n;
  const abs = neg ? -val : val;
  const intPart = abs / DECIMAL_SCALE;
  const fracPart = String(abs % DECIMAL_SCALE).padStart(4, '0');
  const dec = decimals <= 0 ? '' : fracPart.slice(0, Math.min(4, decimals));
  return `${neg ? '-' : ''}${intPart}${dec ? '.' + dec : ''}`;
}

function groupDigits(intDigits: string, sep: string): string {
  return intDigits.replace(/\B(?=(\d{3})+(?!\d))/g, sep);
}

export function localeSeparators(lang: LangCode): { group: string; decimal: string } {
  if (lang === 'en') return { group: ',', decimal: '.' };
  return { group: '\u00A0', decimal: ',' };
}

function roundDecimalString(absDecimal: string, decimals: number): string {
  const [intRaw, fracRaw = ''] = absDecimal.split('.');
  const cleanInt = intRaw.replace(/^0+(?=\d)/, '') || '0';
  if (decimals <= 0) {
    const first = fracRaw[0] ?? '0';
    return first >= '5' ? String(BigInt(cleanInt) + 1n) : cleanInt;
  }
  const digits = cleanInt + fracRaw.padEnd(decimals + 1, '0');
  const keep = digits.slice(0, cleanInt.length + decimals);
  const next = digits[cleanInt.length + decimals] ?? '0';
  let scaled = BigInt(keep);
  if (next >= '5') {
    scaled += 1n;
  }
  const factor = 10n ** BigInt(decimals);
  const outInt = scaled / factor;
  const outFrac = String(scaled % factor).padStart(decimals, '0');
  return `${outInt}.${outFrac}`;
}

/**
 * Formats a Decimal-like string as currency using exact BigInt half-away-from-zero rounding
 * matching Rust backend `q2` (`9.9999 -> 10.00`, `2.3450 -> 2.35`, `-0.0050 -> -0.01`, `-0.0001 -> 0.00`).
 */
export function formatMoney(
  raw: string | number | null | undefined,
  lang: LangCode,
  currencySymbol = '₼',
  decimals = 2
): string {
  const s = toDecimalString(raw);
  if (!s) return '—';
  const neg = s.startsWith('-');
  const abs = neg ? s.slice(1) : s;
  const rounded = roundDecimalString(abs, decimals);
  const isZero = /^0+(\.0+)?$/.test(rounded);
  const [intPart, frac = ''] = rounded.split('.');
  const { group, decimal } = localeSeparators(lang);
  const sign = neg && !isZero ? '−' : '';
  const num = frac ? `${groupDigits(intPart, group)}${decimal}${frac}` : groupDigits(intPart, group);
  return currencySymbol ? `${sign}${num}\u00A0${currencySymbol}` : `${sign}${num}`;
}

/**
 * Preserves server Decimal precision up to 4 fractional digits without dropping real fractions.
 */
export function formatQty(
  raw: string | number | null | undefined,
  lang: LangCode,
  maxDecimals = 4
): string {
  const s = toDecimalString(raw);
  if (!s) return '—';
  const neg = s.startsWith('-');
  const abs = neg ? s.slice(1) : s;
  const [intPart, fracRaw = ''] = abs.split('.');
  const trimmed = fracRaw.slice(0, maxDecimals).replace(/0+$/, '');
  const { group, decimal } = localeSeparators(lang);
  const sign = neg ? '−' : '';
  const grouped = groupDigits(intPart, group);
  return trimmed ? `${sign}${grouped}${decimal}${trimmed}` : `${sign}${grouped}`;
}

/**
 * Exact Decimal-safe shortage to minimum threshold (min_stock_qty - on_hand_qty).
 * Returns "0" when stock meets or exceeds threshold.
 */
export function computeShortageRaw(
  onHand: string | number | null | undefined,
  minQty: string | number | null | undefined
): string {
  const oh = parseScaled4(onHand);
  const mn = parseScaled4(minQty);
  if (oh === null || mn === null || oh >= mn) return '0';
  return formatScaled4(mn - oh, 4).replace(/\.?0+$/, '') || '0';
}

export function compareDecimal(
  a: string | number | null | undefined,
  b: string | number | null | undefined
): number {
  const va = parseScaled4(a);
  const vb = parseScaled4(b);
  if (va === null && vb === null) return 0;
  if (va === null) return -1;
  if (vb === null) return 1;
  if (va < vb) return -1;
  if (va > vb) return 1;
  return 0;
}

export function formatShortDate(iso: string | null | undefined, lang: LangCode): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  const loc = lang === 'az' ? 'az-AZ' : lang === 'en' ? 'en-GB' : 'ru-RU';
  return new Intl.DateTimeFormat(loc, { day: '2-digit', month: '2-digit', year: '2-digit' }).format(d);
}

export function formatTime(iso: string | Date | null | undefined, lang: LangCode): string {
  if (!iso) return '—';
  const d = iso instanceof Date ? iso : new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  const loc = lang === 'az' ? 'az-AZ' : lang === 'en' ? 'en-GB' : 'ru-RU';
  return new Intl.DateTimeFormat(loc, { hour: '2-digit', minute: '2-digit' }).format(d);
}

export function formatDateTime(iso: string | null | undefined, lang: LangCode): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  const loc = lang === 'az' ? 'az-AZ' : lang === 'en' ? 'en-GB' : 'ru-RU';
  return new Intl.DateTimeFormat(loc, {
    day: '2-digit',
    month: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  }).format(d);
}

export interface ParsedApiError {
  message: string;
  fieldErrors: Record<string, string>;
  isNetwork: boolean;
  status: number;
}

export function parseApiError(err: unknown, fallbackMessage: string, networkMessage: string): ParsedApiError {
  const e = err as { status?: number; error?: unknown } | null;
  const status = typeof e?.status === 'number' ? e.status : 0;
  if (status === 0) {
    return { message: networkMessage, fieldErrors: {}, isNetwork: true, status: 0 };
  }
  const fieldErrors: Record<string, string> = {};
  const body = e?.error;
  if (body && typeof body === 'object') {
    const rec = body as Record<string, unknown>;
    for (const [k, v] of Object.entries(rec)) {
      if (k === 'detail' || k === 'error' || k === 'non_field_errors') continue;
      if (Array.isArray(v) && v.length > 0) fieldErrors[k] = String(v[0]);
      else if (typeof v === 'string') fieldErrors[k] = v;
    }
    const detail = rec['detail'];
    if (typeof detail === 'string' && detail.trim()) {
      return { message: detail, fieldErrors, isNetwork: false, status };
    }
    const nfe = rec['non_field_errors'];
    if (Array.isArray(nfe) && nfe.length > 0) {
      return { message: String(nfe[0]), fieldErrors, isNetwork: false, status };
    }
    const firstField = Object.values(fieldErrors)[0];
    if (firstField) {
      return { message: firstField, fieldErrors, isNetwork: false, status };
    }
  }
  return { message: fallbackMessage, fieldErrors, isNetwork: false, status };
}
