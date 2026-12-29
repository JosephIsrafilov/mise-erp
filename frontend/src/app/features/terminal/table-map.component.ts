import { Component, EventEmitter, Output, computed, input, signal } from '@angular/core';
import { TranslatePipe } from '@ngx-translate/core';

import { DiningTable, DiningZone } from '../../core/restaurant.models';

@Component({
  selector: 'mise-table-map',
  standalone: true,
  imports: [TranslatePipe],
  template: `
    <div class="tmap-wrap" data-testid="terminal-table-map">
      @if (zones().length > 1) {
        <div class="zone-tabs">
          @for (z of zones(); track z.id) {
            <button
              type="button"
              class="zone-pill"
              [class.active]="activeZoneId() === z.id || (!activeZoneId() && $index === 0)"
              (click)="activeZoneId.set(z.id)"
            >
              {{ z.name }}
              <span class="z-cnt">{{ z.tables.length }}</span>
            </button>
          }
        </div>
      }

      @if (visibleTables().length === 0) {
        <div class="empty-tables">{{ 'TERM.NO_TABLES' | translate }}</div>
      } @else {
        <div class="tables-grid">
          @for (t of visibleTables(); track t.id) {
            <button
              type="button"
              class="table-card"
              [class.st-free]="t.visual_status === 'free'"
              [class.st-open]="t.visual_status === 'open'"
              [class.st-cooking]="t.visual_status === 'cooking'"
              [class.st-ready]="t.visual_status === 'ready'"
              [class.selected]="selectedTableId() === t.id"
              (click)="tablePicked.emit(t)"
              [attr.data-testid]="'table-card-' + t.code"
            >
              <div class="tc-head">
                <span class="tc-code">{{ t.name }}</span>
                <span class="tc-seats">{{ t.seats_count }} 👤</span>
              </div>
              <div class="tc-status">
                @if (t.visual_status === 'free') {
                  {{ 'TERM.TABLE_FREE' | translate }}
                } @else if (t.visual_status === 'ready') {
                  <span class="ready-pulse">● {{ 'TERM.TABLE_READY' | translate }} ({{ t.ready_lines_count }})</span>
                } @else if (t.visual_status === 'cooking') {
                  {{ 'TERM.TABLE_COOKING' | translate }} ({{ t.queued_lines_count }})
                } @else {
                  {{ 'TERM.TABLE_OPEN' | translate }}
                }
              </div>
              @if (t.open_order_id) {
                <div class="tc-meta">
                  <strong class="tc-sum">{{ t.open_total }} ₼</strong>
                  <span class="tc-time">{{ t.elapsed_minutes ?? 0 }}m</span>
                </div>
              }
            </button>
          }
        </div>
      }
    </div>
  `,
  styles: `
    .tmap-wrap { display: flex; flex-direction: column; gap: 12px; }
    .zone-tabs { display: flex; gap: 8px; overflow-x: auto; padding-bottom: 2px; }
    .zone-pill {
      display: inline-flex; align-items: center; gap: 6px;
      min-height: 40px; padding: 0 14px; border-radius: 999px;
      border: 1px solid #334155; background: #1e293b; color: #cbd5e1;
      font-size: 13.5px; font-weight: 600; cursor: pointer; white-space: nowrap;
    }
    .zone-pill.active { background: #0e7c66; border-color: #10b981; color: #fff; }
    .z-cnt { font-size: 11px; padding: 1px 6px; border-radius: 99px; background: rgba(255,255,255,0.16); }

    .tables-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(136px, 1fr)); gap: 10px; }
    .table-card {
      display: flex; flex-direction: column; justify-content: space-between;
      min-height: 104px; padding: 12px; border-radius: 14px; border: 2px solid #334155;
      background: #172033; color: #f1f5f9; text-align: left; cursor: pointer;
      transition: transform 0.08s ease, border-color 0.12s ease;
    }
    .table-card:active { transform: scale(0.97); }
    .table-card.selected { box-shadow: 0 0 0 3px #2dd4bf; }
    .table-card.st-free { border-color: #334155; background: #172033; }
    .table-card.st-open { border-color: #3b82f6; background: #172554; }
    .table-card.st-cooking { border-color: #f59e0b; background: #3b2606; }
    .table-card.st-ready { border-color: #10b981; background: #064e3b; animation: readyGlow 1.6s ease-in-out infinite; }
    @keyframes readyGlow {
      0%, 100% { box-shadow: 0 0 0 0 rgba(16, 185, 129, 0.45); }
      50% { box-shadow: 0 0 0 6px rgba(16, 185, 129, 0); }
    }
    .tc-head { display: flex; justify-content: space-between; align-items: center; gap: 4px; }
    .tc-code { font-size: 16px; font-weight: 700; }
    .tc-seats { font-size: 11.5px; color: #94a3b8; }
    .tc-status { font-size: 12px; font-weight: 600; color: #cbd5e1; }
    .ready-pulse { color: #6ee7b7; font-weight: 700; }
    .tc-meta { display: flex; justify-content: space-between; align-items: baseline; font-family: 'IBM Plex Mono', monospace; }
    .tc-sum { font-size: 14px; color: #ffffff; }
    .tc-time { font-size: 11.5px; color: #cbd5e1; }
    .empty-tables { padding: 32px; text-align: center; color: #94a3b8; font-size: 14px; }
  `,
})
export class TableMapComponent {
  readonly zones = input<DiningZone[]>([]);
  readonly selectedTableId = input<string | null>(null);
  @Output() tablePicked = new EventEmitter<DiningTable>();

  readonly activeZoneId = signal<string>('');
  readonly visibleTables = computed(() => {
    const list = this.zones();
    const z = list.find((x) => x.id === this.activeZoneId()) ?? list[0];
    return z?.tables ?? [];
  });
}
