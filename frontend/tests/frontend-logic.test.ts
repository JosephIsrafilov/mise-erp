import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { describe, it } from 'node:test';

import {
  compareDecimal,
  computeShortageRaw,
  formatMoney,
  formatQty,
  parseApiError,
} from '../src/app/core/format.ts';
import {
  RequestSequence,
  canSwitchScope,
  moveHighlight,
  resolveEnterSelection,
} from '../src/app/core/variant-picker.logic.ts';
import {
  computeModifiedUnitPrice,
  computeSkewerPreview,
  formatElapsedTimer,
  isSuspiciousQty,
  kdsTimerSeverity,
  splitEqualCents,
} from '../src/app/core/terminal.logic.ts';
import type { VariantOption } from '../src/app/core/variant-picker.logic.ts';

const sampleVariants: VariantOption[] = [
  {
    variantId: 'v-1',
    productId: 'p-1',
    productName: 'Футболка Nordline',
    variantName: 'M / Белая',
    sku: 'APP-TSH-001-M',
    barcodes: ['4601000000001'],
    uomSymbol: 'шт',
    trackInventory: true,
    onHandQty: '10.0000',
    availableQty: '8.0000',
  },
  {
    variantId: 'v-2',
    productId: 'p-1',
    productName: 'Футболка Nordline',
    variantName: 'L / Белая',
    sku: 'APP-TSH-001-L',
    barcodes: ['4601000000001'],
    uomSymbol: 'шт',
    trackInventory: true,
    onHandQty: '4.0000',
    availableQty: '4.0000',
  },
];

describe('format.ts (Decimal-safe locale formatter)', () => {
  it('formats ru, az, and en currency values with exact separators and q2 half-away-from-zero rounding', () => {
    assert.equal(formatMoney('11995.84', 'ru'), '11\u00A0995,84\u00A0₼');
    assert.equal(formatMoney('11995.84', 'az'), '11\u00A0995,84\u00A0₼');
    assert.equal(formatMoney('11995.84', 'en'), '11,995.84\u00A0₼');
    assert.equal(formatMoney('-25.5', 'ru'), '−25,50\u00A0₼');
    assert.equal(formatMoney('9.9999', 'ru'), '10,00\u00A0₼');
    assert.equal(formatMoney('9.9999', 'az'), '10,00\u00A0₼');
    assert.equal(formatMoney('9.9999', 'en'), '10.00\u00A0₼');
    assert.equal(formatMoney('2.3450', 'ru'), '2,35\u00A0₼');
    assert.equal(formatMoney('2.3450', 'az'), '2,35\u00A0₼');
    assert.equal(formatMoney('2.3450', 'en'), '2.35\u00A0₼');
    assert.equal(formatMoney('-0.0050', 'ru'), '−0,01\u00A0₼');
    assert.equal(formatMoney('-0.0050', 'az'), '−0,01\u00A0₼');
    assert.equal(formatMoney('-0.0050', 'en'), '−0.01\u00A0₼');
    assert.equal(formatMoney('-0.0001', 'ru'), '0,00\u00A0₼');
    assert.equal(formatMoney('-0.0001', 'az'), '0,00\u00A0₼');
    assert.equal(formatMoney('-0.0001', 'en'), '0.00\u00A0₼');
    assert.equal(formatMoney(null, 'ru'), '—');
    assert.equal(formatMoney(null, 'az'), '—');
    assert.equal(formatMoney(null, 'en'), '—');
  });

  it('preserves fractional quantity precision up to 4 decimals without float drift', () => {
    assert.equal(formatQty('12.3450', 'ru'), '12,345');
    assert.equal(formatQty('1000.0000', 'ru'), '1\u00A0000');
    assert.equal(formatQty('0.1234', 'en'), '0.1234');
    assert.equal(formatQty('2.5000', 'az'), '2,5');
  });

  it('computes shortage to minimum threshold safely without float arithmetic', () => {
    assert.equal(computeShortageRaw('0.1', '0.3'), '0.2');
    assert.equal(computeShortageRaw('4.0000', '8.0000'), '4');
    assert.equal(computeShortageRaw('8.0000', '8.0000'), '0');
    assert.equal(computeShortageRaw('12', '8'), '0');
    assert.equal(compareDecimal('1.2500', '1.25'), 0);
    assert.equal(compareDecimal('2.0001', '2'), 1);
  });

  it('parses network, field, and detail errors cleanly', () => {
    const net = parseApiError({ status: 0 }, 'Fallback', 'No network');
    assert.equal(net.isNetwork, true);
    assert.equal(net.message, 'No network');

    const field = parseApiError(
      { status: 400, error: { sku: ['SKU already exists.'] } },
      'Fallback',
      'No network'
    );
    assert.equal(field.fieldErrors['sku'], 'SKU already exists.');
    assert.equal(field.message, 'SKU already exists.');

    const detail = parseApiError(
      { status: 409, error: { detail: 'Insufficient stock.' } },
      'Fallback',
      'No network'
    );
    assert.equal(detail.message, 'Insufficient stock.');
  });
});

describe('variant-picker.logic.ts (barcode ambiguity & stale-branch guard)', () => {
  it('never silently selects the first variant on ambiguous barcode match', () => {
    const res = resolveEnterSelection('4601000000001', sampleVariants, -1);
    assert.deepEqual(res, { kind: 'ambiguous', count: 2 });
  });

  it('selects unambiguously when single option or explicit keyboard highlight is set', () => {
    const single = resolveEnterSelection('APP-TSH-001-L', [sampleVariants[1]], -1);
    assert.equal(single.kind, 'select');
    if (single.kind === 'select') assert.equal(single.option.variantId, 'v-2');

    const highlighted = resolveEnterSelection('4601000000001', sampleVariants, 1);
    assert.equal(highlighted.kind, 'select');
    if (highlighted.kind === 'select') assert.equal(highlighted.option.variantId, 'v-2');
  });

  it('wraps keyboard navigation cleanly', () => {
    assert.equal(moveHighlight(-1, 1, 2), 0);
    assert.equal(moveHighlight(-1, -1, 2), 1);
    assert.equal(moveHighlight(1, 1, 2), 0);
    assert.equal(moveHighlight(0, -1, 2), 1);
    assert.equal(moveHighlight(0, 1, 0), -1);
  });

  it('discards stale async request tokens and respects unsaved-form switch guards', () => {
    const seq = new RequestSequence();
    const t1 = seq.next();
    const t2 = seq.next();
    assert.equal(seq.isLatest(t1), false);
    assert.equal(seq.isLatest(t2), true);
    seq.invalidate();
    assert.equal(seq.isLatest(t2), false);

    assert.equal(canSwitchScope('b1', 'b1', []), false);
    assert.equal(canSwitchScope('b1', 'b2', [{ allowSwitch: () => false }]), false);
    assert.equal(canSwitchScope('b1', 'b2', [{ allowSwitch: () => true }]), true);
  });
});

function flattenKeys(obj: Record<string, unknown>, prefix = ''): string[] {
  const keys: string[] = [];
  for (const [k, v] of Object.entries(obj)) {
    const full = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === 'object' && !Array.isArray(v)) {
      keys.push(...flattenKeys(v as Record<string, unknown>, full));
    } else {
      keys.push(full);
    }
  }
  return keys.sort();
}

describe('i18n parity and user-facing copy hygiene', () => {
  const i18nDir = path.resolve(import.meta.dirname, '..', 'public', 'i18n');
  const ru = JSON.parse(fs.readFileSync(path.join(i18nDir, 'ru.json'), 'utf8')) as Record<string, unknown>;
  const az = JSON.parse(fs.readFileSync(path.join(i18nDir, 'az.json'), 'utf8')) as Record<string, unknown>;
  const en = JSON.parse(fs.readFileSync(path.join(i18nDir, 'en.json'), 'utf8')) as Record<string, unknown>;

  it('keeps identical key sets across RU, AZ, and EN', () => {
    const ruKeys = flattenKeys(ru);
    assert.deepEqual(flattenKeys(az), ruKeys);
    assert.deepEqual(flattenKeys(en), ruKeys);
  });

  it('contains no internal technical jargon in working UI dictionaries', () => {
    const forbidden = [
      /\bodoo\b/i,
      /\bpostgresql\b/i,
      /\bjwt\b/i,
      /\brbac\b/i,
      /\.env\b/i,
      /finance\.view_cost/i,
      /profile\.manage/i,
      /category\.manage/i,
      /серверной пагинац/i,
    ];
    for (const [lang, raw] of [
      ['ru', JSON.stringify(ru)],
      ['az', JSON.stringify(az)],
      ['en', JSON.stringify(en)],
    ] as const) {
      for (const re of forbidden) {
        assert.equal(re.test(raw), false, `${lang}.json leaked forbidden term matching ${re}`);
      }
    }
  });
});

describe('terminal.logic.ts (Sprint 05 modifiers, split check, KDS timers & skewer math)', () => {
  it('computes modified unit price with BigInt penny precision', () => {
    assert.equal(computeModifiedUnitPrice('4.50', ['2.00', '1.00', '0.00']), '7.50');
    assert.equal(computeModifiedUnitPrice('4.50', ['0.50', '2.00']), '7.00');
  });

  it('splits bills equally without penny drift on remainder', () => {
    assert.deepEqual(splitEqualCents('10.00', 3), ['3.33', '3.33', '3.34']);
    assert.deepEqual(splitEqualCents('48.00', 2), ['24.00', '24.00']);
    assert.deepEqual(splitEqualCents('1.00', 4), ['0.25', '0.25', '0.25', '0.25']);
  });

  it('flags suspicious quantities and computes KDS timer urgency & skewer preview', () => {
    assert.equal(isSuspiciousQty(1), false);
    assert.equal(isSuspiciousQty(11), true);
    assert.equal(kdsTimerSeverity(120), 'ok');
    assert.equal(kdsTimerSeverity(300), 'warn');
    assert.equal(kdsTimerSeverity(600), 'urgent');
    assert.equal(formatElapsedTimer(125), '02:05');
    assert.equal(computeSkewerPreview('25', '72'), '18.00');
  });
});
