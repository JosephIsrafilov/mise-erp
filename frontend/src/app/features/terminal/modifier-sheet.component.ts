import { Component, EventEmitter, Input, OnChanges, Output, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslatePipe } from '@ngx-translate/core';

import { I18nService } from '../../core/i18n.service';
import { ModifierGroup, ModifierOption, TerminalMenuItem } from '../../core/restaurant.models';
import { computeModifiedUnitPrice } from '../../core/terminal.logic';

export interface ModifierSelectionResult {
  item: TerminalMenuItem;
  qty: number;
  modifierIds: string[];
  modifierNames: string[];
  unitPrice: string;
  guestNo: number;
  courseNo: number;
  notes: string;
}

@Component({
  selector: 'mise-modifier-sheet',
  standalone: true,
  imports: [FormsModule, TranslatePipe],
  template: `
    <div class="sheet-bg" (click)="cancelled.emit()"></div>
    <div class="sheet-panel" role="dialog" data-testid="modifier-sheet">
      <div class="sheet-head">
        <div>
          <div class="s-title">{{ item.product_name }}</div>
          <div class="s-sub">{{ item.retail_price }} ₼</div>
        </div>
        <button type="button" class="s-close" (click)="cancelled.emit()">✕</button>
      </div>

      <div class="sheet-body">
        @for (g of item.modifier_groups; track g.id) {
          <div class="mod-group">
            <div class="mg-label">
              {{ i18n.pick(g.name_i18n, g.code) }}
              @if (g.selection_mode === 'single_required') {
                <span class="req-dot">*</span>
              }
            </div>
            <div class="chips">
              @for (m of g.modifiers; track m.id) {
                <button
                  type="button"
                  class="chip"
                  [class.active]="isSelected(m.id)"
                  (click)="toggleMod(g, m)"
                  [attr.data-testid]="'mod-chip-' + m.code"
                >
                  <span>{{ i18n.pick(m.name_i18n, m.code) }}</span>
                  @if (m.price_delta !== '0.00') {
                    <span class="c-delta">+{{ m.price_delta }} ₼</span>
                  }
                </button>
              }
            </div>
          </div>
        }

        <div class="meta-row">
          <div class="meta-col">
            <label>{{ 'TERM.GUEST' | translate }}</label>
            <div class="seg">
              @for (gno of [1,2,3,4]; track gno) {
                <button type="button" [class.active]="guestNo() === gno" (click)="guestNo.set(gno)">{{ gno }}</button>
              }
            </div>
          </div>
          <div class="meta-col">
            <label>{{ 'TERM.COURSE' | translate }}</label>
            <div class="seg">
              @for (cno of [1,2]; track cno) {
                <button type="button" [class.active]="courseNo() === cno" (click)="courseNo.set(cno)">{{ cno }}</button>
              }
            </div>
          </div>
        </div>

        <input
          type="text"
          class="note-input"
          [placeholder]="'TERM.KITCHEN_NOTE' | translate"
          [(ngModel)]="notes"
        />
      </div>

      <div class="sheet-foot">
        <div class="qty-step">
          <button type="button" (click)="step(-1)">−</button>
          <span>{{ qty() }}</span>
          <button type="button" (click)="step(1)">+</button>
        </div>
        <button type="button" class="add-btn" (click)="confirm()" data-testid="modifier-add-btn">
          {{ 'TERM.ADD' | translate }} · {{ lineTotal() }} ₼
        </button>
      </div>
    </div>
  `,
  styles: `
    .sheet-bg { position: fixed; inset: 0; background: rgba(2, 6, 23, 0.72); z-index: 90; }
    .sheet-panel {
      position: fixed; left: 50%; bottom: 0; transform: translateX(-50%);
      width: min(560px, 100vw); max-height: 88dvh;
      background: #0f172a; color: #f8fafc; border: 1px solid #334155;
      border-radius: 20px 20px 0 0; z-index: 91;
      display: flex; flex-direction: column; overflow: hidden;
      padding-bottom: env(safe-area-inset-bottom, 0px);
    }
    .sheet-head { display: flex; justify-content: space-between; align-items: center; padding: 16px 18px; border-bottom: 1px solid #1e293b; }
    .s-title { font-size: 18px; font-weight: 700; }
    .s-sub { font-size: 13px; color: #34d399; font-family: 'IBM Plex Mono', monospace; }
    .s-close { width: 40px; height: 40px; border-radius: 10px; border: 1px solid #334155; background: #1e293b; color: #e2e8f0; font-size: 16px; cursor: pointer; }
    .sheet-body { padding: 14px 18px; overflow-y: auto; display: flex; flex-direction: column; gap: 14px; }
    .mg-label { font-size: 12px; text-transform: uppercase; letter-spacing: 0.06em; color: #94a3b8; font-weight: 700; margin-bottom: 8px; }
    .req-dot { color: #f59e0b; }
    .chips { display: flex; flex-wrap: wrap; gap: 8px; }
    .chip {
      display: inline-flex; align-items: center; gap: 6px;
      min-height: 46px; padding: 0 14px; border-radius: 12px;
      border: 2px solid #334155; background: #1e293b; color: #e2e8f0;
      font-size: 14px; font-weight: 600; cursor: pointer;
    }
    .chip.active { border-color: #10b981; background: #064e3b; color: #ffffff; }
    .c-delta { font-size: 12px; color: #6ee7b7; font-family: 'IBM Plex Mono', monospace; }
    .meta-row { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
    .meta-col label { display: block; font-size: 11px; color: #94a3b8; text-transform: uppercase; margin-bottom: 6px; font-weight: 700; }
    .seg { display: flex; gap: 6px; }
    .seg button { flex: 1; min-height: 38px; border-radius: 8px; border: 1px solid #334155; background: #1e293b; color: #cbd5e1; font-weight: 700; cursor: pointer; }
    .seg button.active { background: #0e7c66; border-color: #10b981; color: #fff; }
    .note-input { width: 100%; min-height: 44px; border-radius: 10px; border: 1px solid #334155; background: #1e293b; color: #f8fafc; padding: 0 12px; font-size: 14px; box-sizing: border-box; }
    .sheet-foot { display: flex; gap: 10px; padding: 12px 18px; border-top: 1px solid #1e293b; background: #0b1120; }
    .qty-step { display: flex; align-items: center; gap: 8px; background: #1e293b; border-radius: 12px; padding: 4px; }
    .qty-step button { width: 42px; height: 42px; border-radius: 8px; border: none; background: #334155; color: #fff; font-size: 20px; cursor: pointer; }
    .qty-step span { min-width: 24px; text-align: center; font-weight: 700; font-size: 16px; }
    .add-btn { flex: 1; min-height: 50px; border-radius: 12px; border: none; background: #0e7c66; color: #fff; font-size: 16px; font-weight: 700; cursor: pointer; }
  `,
})
export class ModifierSheetComponent implements OnChanges {
  readonly i18n = inject(I18nService);
  @Input({ required: true }) item!: TerminalMenuItem;
  @Output() added = new EventEmitter<ModifierSelectionResult>();
  @Output() cancelled = new EventEmitter<void>();

  readonly selected = signal<Map<string, ModifierOption>>(new Map());
  readonly qty = signal(1);
  readonly guestNo = signal(1);
  readonly courseNo = signal(1);
  notes = '';

  ngOnChanges(): void {
    const init = new Map<string, ModifierOption>();
    for (const g of this.item?.modifier_groups ?? []) {
      const def = g.modifiers.find((m) => m.is_default);
      if (def) init.set(def.id, def);
    }
    this.selected.set(init);
    this.qty.set(1);
    this.guestNo.set(1);
    this.courseNo.set(1);
    this.notes = '';
  }

  isSelected(id: string): boolean {
    return this.selected().has(id);
  }

  toggleMod(group: ModifierGroup, mod: ModifierOption): void {
    const next = new Map(this.selected());
    if (group.selection_mode === 'single_required' || group.selection_mode === 'single_optional') {
      const was = next.has(mod.id);
      for (const m of group.modifiers) next.delete(m.id);
      if (!was || group.selection_mode === 'single_required') {
        next.set(mod.id, mod);
      }
    } else if (next.has(mod.id)) {
      next.delete(mod.id);
    } else {
      next.set(mod.id, mod);
    }
    this.selected.set(next);
  }

  step(delta: number): void {
    this.qty.update((v) => Math.max(1, v + delta));
  }

  unitPrice(): string {
    const deltas = Array.from(this.selected().values()).map((m) => m.price_delta);
    return computeModifiedUnitPrice(this.item.retail_price, deltas);
  }

  lineTotal(): string {
    const up = this.unitPrice();
    const [i, f = '00'] = up.split('.');
    const cents = (BigInt(i) * 100n + BigInt((f + '00').slice(0, 2))) * BigInt(this.qty());
    return `${cents / 100n}.${String(cents % 100n).padStart(2, '0')}`;
  }

  confirm(): void {
    const mods = Array.from(this.selected().values());
    this.added.emit({
      item: this.item,
      qty: this.qty(),
      modifierIds: mods.map((m) => m.id),
      modifierNames: mods.map((m) => this.i18n.pick(m.name_i18n, m.code)),
      unitPrice: this.unitPrice(),
      guestNo: this.guestNo(),
      courseNo: this.courseNo(),
      notes: this.notes.trim(),
    });
  }
}
