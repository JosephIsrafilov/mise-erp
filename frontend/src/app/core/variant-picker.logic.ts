export type VariantStockStatus = 'ok' | 'zero' | 'error' | 'not_tracked' | 'no_warehouse';

export interface VariantOption {
  variantId: string;
  productId: string;
  productName: string;
  variantName: string;
  sku: string;
  barcodes: string[];
  uomSymbol: string;
  trackInventory: boolean;
  onHandQty: string | null;
  availableQty: string | null;
  stockStatus?: VariantStockStatus;
}

export type EnterResolution =
  | { kind: 'select'; option: VariantOption }
  | { kind: 'ambiguous'; count: number }
  | { kind: 'none' };

export function moveHighlight(current: number, delta: number, length: number): number {
  if (length <= 0) return -1;
  if (current < 0) return delta >= 0 ? 0 : length - 1;
  return (current + delta + length) % length;
}

/**
 * Prevents silent selection of the first match when multiple variants match a barcode or query.
 * Unambiguous single match (or active keyboard highlight) resolves cleanly.
 */
export function resolveEnterSelection(
  query: string,
  options: VariantOption[],
  activeIndex: number
): EnterResolution {
  if (options.length === 0) return { kind: 'none' };
  if (activeIndex >= 0 && activeIndex < options.length) {
    return { kind: 'select', option: options[activeIndex] };
  }
  const q = query.trim().toLowerCase();
  if (q) {
    const exactBarcode = options.filter((o) =>
      o.barcodes.some((bc) => bc.trim().toLowerCase() === q)
    );
    if (exactBarcode.length === 1) return { kind: 'select', option: exactBarcode[0] };
    if (exactBarcode.length > 1) return { kind: 'ambiguous', count: exactBarcode.length };
  }
  if (options.length === 1) return { kind: 'select', option: options[0] };
  return { kind: 'ambiguous', count: options.length };
}

/**
 * Monotonic request sequence guard to discard stale out-of-order responses.
 */
export class RequestSequence {
  private seq = 0;

  next(): number {
    this.seq += 1;
    return this.seq;
  }

  isLatest(token: number): boolean {
    return token === this.seq;
  }

  invalidate(): void {
    this.seq += 1;
  }
}

export interface BranchSwitchGuard {
  allowSwitch: () => boolean;
}

export function canSwitchScope(
  currentId: string,
  nextId: string,
  guards: Iterable<BranchSwitchGuard>
): boolean {
  if (!nextId || nextId === currentId) return false;
  for (const g of guards) {
    if (!g.allowSwitch()) return false;
  }
  return true;
}
