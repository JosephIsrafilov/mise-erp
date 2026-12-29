import { Component, OnDestroy, OnInit, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslatePipe } from '@ngx-translate/core';
import { forkJoin } from 'rxjs';

import { AuthService } from '../../core/auth.service';
import { I18nService } from '../../core/i18n.service';
import { LangCode } from '../../core/models';
import { RestaurantApiService } from '../../core/restaurant-api.service';
import { KdsTicket } from '../../core/restaurant.models';
import { TenantService } from '../../core/tenant.service';
import { formatElapsedTimer, kdsTimerSeverity } from '../../core/terminal.logic';

@Component({
  selector: 'mise-kds-screen',
  standalone: true,
  imports: [RouterLink, TranslatePipe],
  template: `
    <div class="kds-root" data-testid="kds-root">
      <header class="kds-top">
        <div class="kt-left">
          <h1>Mise KDS</h1>
          <span class="live-pill" [class.on]="sseLive()">{{ sseLive() ? 'LIVE' : 'SYNC' }}</span>
          <span class="cnt-pill" data-testid="kds-ticket-count">{{ tickets().length }}</span>
          <div class="st-filters">
            @for (st of stations; track st) {
              <button type="button" [class.active]="station() === st" (click)="setStation(st)" [attr.data-testid]="'kds-station-' + st">
                {{ 'KDS.STATION_' + st.toUpperCase() | translate }}
              </button>
            }
          </div>
        </div>
        <div class="kt-right">
          <button type="button" class="kt-btn" (click)="soundOn.set(!soundOn())" [title]="'KDS.SOUND_TOGGLE' | translate" data-testid="kds-sound-btn">
            {{ soundOn() ? '🔊' : '🔇' }}
          </button>
          <button type="button" class="kt-btn kt-lang" (click)="cycleLang()" data-testid="kds-lang-btn">
            {{ i18n.currentLang().toUpperCase() }}
          </button>
          <span class="kds-user">{{ auth.currentUser()?.full_name }}</span>
          <a routerLink="/terminal" class="kt-link">{{ 'NAV.TERMINAL' | translate }}</a>
          @if (tenant.hasPermission('finance.view_reports')) {
            <a routerLink="/dashboard" class="kt-link">⚙</a>
          }
        </div>
      </header>

      <main class="kds-grid" data-testid="kds-tickets-grid">
        @if (tickets().length === 0) {
          <div class="kds-empty">{{ 'KDS.NO_TICKETS' | translate }}</div>
        } @else {
          @for (tk of tickets(); track tk.order_id) {
            <article
              class="kds-card"
              [class]="'sev-' + severity(tk.elapsed_seconds + tickOffset())"
              [attr.data-testid]="'kds-ticket-' + tk.order_number"
            >
              <div class="kc-head">
                <div>
                  <div class="kc-label-row">
                    <span class="kc-label">{{ tk.label }}</span>
                    @if (tk.order_type === 'takeaway') {
                      <span class="takeaway-pill">📦 {{ 'TERM.TAKEAWAY' | translate }}</span>
                    }
                  </div>
                  <div class="kc-type">{{ 'TERM.' + tk.order_type.toUpperCase() | translate }} · {{ tk.waiter_name }}</div>
                </div>
                <div class="kc-head-right">
                  <div class="kc-timer">{{ fmtTimer(tk.elapsed_seconds + tickOffset()) }}</div>
                  @if (batchActionLabel(tk); as bl) {
                    <button
                      type="button"
                      class="batch-btn"
                      [class]="'bb-' + bl.next"
                      (click)="advanceAll(tk, bl.next)"
                      [attr.data-testid]="'kds-batch-' + tk.order_number"
                    >
                      {{ bl.key | translate }}
                    </button>
                  }
                </div>
              </div>

              <div class="kc-lines">
                @for (ln of tk.lines; track ln.line_id) {
                  <div class="kl-row" [class]="'kls-' + ln.kds_status" [attr.data-testid]="'kds-line-' + ln.line_id">
                    <div class="kl-info">
                      <div class="kl-title">
                        <span class="kl-qty">{{ stripQty(ln.qty) }}×</span>
                        <strong>{{ ln.product_name }}</strong>
                      </div>
                      @if (ln.modifiers.length > 0) {
                        <div class="kl-mods">
                          @for (m of ln.modifiers; track $index) {
                            <span class="mod-pill">{{ m }}</span>
                          }
                        </div>
                      }
                      @if (ln.notes) {
                        <div class="kl-note">⚠ {{ ln.notes }}</div>
                      }
                    </div>

                    <div class="kl-actions">
                      @if (ln.kds_status === 'queued') {
                        <button type="button" class="btn-prep" (click)="advance(ln.line_id, 'preparing')" [attr.data-testid]="'kds-prep-' + ln.line_id">
                          {{ 'KDS.START' | translate }}
                        </button>
                      } @else if (ln.kds_status === 'preparing') {
                        <button type="button" class="btn-ready" (click)="advance(ln.line_id, 'ready')" [attr.data-testid]="'kds-ready-' + ln.line_id">
                          {{ 'KDS.MARK_READY' | translate }}
                        </button>
                      } @else if (ln.kds_status === 'ready') {
                        <button type="button" class="btn-serve" (click)="advance(ln.line_id, 'served')" [attr.data-testid]="'kds-served-' + ln.line_id">
                          ✓ {{ 'KDS.SERVED_BTN' | translate }}
                        </button>
                      }
                    </div>
                  </div>
                }
              </div>
            </article>
          }
        }
      </main>
    </div>
  `,
  styles: `
    .kds-root { height: 100dvh; max-height: 100dvh; background: #020617; color: #f8fafc; display: flex; flex-direction: column; overflow: hidden; font-family: 'IBM Plex Sans', system-ui, sans-serif; }
    .kds-top { min-height: 54px; padding: 6px 14px; background: #0f172a; border-bottom: 1px solid #1e293b; display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; flex-shrink: 0; }
    .kt-left, .kt-right { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    .kds-top h1 { margin: 0; font-size: 18px; letter-spacing: -0.02em; color: #f8fafc; }
    .live-pill { font-size: 10.5px; font-weight: 800; padding: 3px 8px; border-radius: 99px; background: #334155; color: #cbd5e1; }
    .live-pill.on { background: #064e3b; color: #34d399; }
    .cnt-pill { font-size: 12px; font-weight: 800; padding: 2px 9px; border-radius: 99px; background: #1e293b; color: #fcd34d; border: 1px solid #334155; font-family: 'IBM Plex Mono', monospace; }
    .st-filters { display: flex; gap: 6px; }
    .st-filters button { height: 34px; padding: 0 12px; border-radius: 8px; border: 1px solid #334155; background: #1e293b; color: #cbd5e1; font-weight: 700; cursor: pointer; }
    .st-filters button.active { background: #f59e0b; border-color: #fbbf24; color: #451a03; }
    .kds-user { font-size: 12.5px; color: #94a3b8; }
    .kt-link, .kt-btn { padding: 6px 10px; border-radius: 8px; border: 1px solid #334155; background: #1e293b; color: #f8fafc; text-decoration: none; font-size: 12.5px; font-weight: 600; cursor: pointer; }
    .kt-lang { min-width: 38px; font-family: 'IBM Plex Mono', monospace; }

    .kds-grid { flex: 1; overflow-y: auto; padding: 14px; display: grid; grid-template-columns: repeat(auto-fill, minmax(310px, 1fr)); gap: 14px; align-content: start; }
    .kds-empty { grid-column: 1 / -1; text-align: center; padding: 80px 16px; color: #64748b; font-size: 20px; font-weight: 600; }
    .kds-card { border-radius: 16px; background: #0f172a; border: 2px solid #334155; overflow: hidden; display: flex; flex-direction: column; }
    .kds-card.sev-ok { border-color: #10b981; }
    .kds-card.sev-warn { border-color: #f59e0b; }
    .kds-card.sev-urgent { border-color: #ef4444; }
    .kc-head { padding: 12px 14px; background: #1e293b; display: flex; justify-content: space-between; align-items: center; gap: 8px; }
    .kc-label-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    .kc-label { font-size: 22px; font-weight: 900; }
    .takeaway-pill { font-size: 11px; font-weight: 800; padding: 3px 8px; border-radius: 99px; background: #92400e; color: #fef3c7; border: 1px solid #f59e0b; }
    .kc-type { font-size: 12px; color: #cbd5e1; margin-top: 2px; }
    .kc-head-right { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; }
    .kc-timer { font-size: 21px; font-weight: 800; font-family: 'IBM Plex Mono', monospace; color: #fcd34d; }
    .batch-btn { min-height: 28px; padding: 0 10px; border-radius: 8px; border: none; font-size: 11.5px; font-weight: 800; cursor: pointer; white-space: nowrap; }
    .bb-preparing { background: #f59e0b; color: #451a03; }
    .bb-ready { background: #10b981; color: #052e16; }
    .bb-served { background: #334155; color: #f8fafc; }

    .kc-lines { padding: 10px; display: flex; flex-direction: column; gap: 8px; }
    .kl-row { padding: 10px; border-radius: 10px; background: #172033; border: 1px solid #334155; display: flex; justify-content: space-between; align-items: center; gap: 10px; }
    .kl-row.kls-preparing { border-color: #f59e0b; background: #3b2606; }
    .kl-row.kls-ready { border-color: #10b981; background: #064e3b; }
    .kl-title { font-size: 16px; display: flex; align-items: center; gap: 6px; }
    .kl-qty { font-size: 19px; font-weight: 900; color: #fbbf24; }
    .kl-mods { display: flex; flex-wrap: wrap; gap: 5px; margin-top: 6px; }
    .mod-pill { font-size: 12px; font-weight: 800; padding: 3px 8px; border-radius: 6px; background: #7c2d12; color: #ffedd5; text-transform: uppercase; }
    .kl-note { margin-top: 4px; font-size: 12px; color: #fde047; }
    .kl-actions button { min-width: 104px; min-height: 48px; border-radius: 10px; border: none; font-size: 13.5px; font-weight: 800; cursor: pointer; }
    .btn-prep { background: #f59e0b; color: #451a03; }
    .btn-ready { background: #10b981; color: #052e16; }
    .btn-serve { background: #334155; color: #e2e8f0; }
  `,
})
export class KdsScreenComponent implements OnInit, OnDestroy {
  readonly auth = inject(AuthService);
  readonly tenant = inject(TenantService);
  readonly i18n = inject(I18nService);
  private readonly restApi = inject(RestaurantApiService);

  readonly stations = ['all', 'doner', 'hot', 'bar'];
  readonly station = signal('all');
  readonly tickets = signal<KdsTicket[]>([]);
  readonly sseLive = signal(false);
  readonly soundOn = signal(true);
  readonly tickOffset = signal(0);
  readonly severity = kdsTimerSeverity;
  readonly fmtTimer = formatElapsedTimer;

  private sseCleanup: (() => void) | null = null;
  private tickTimer: ReturnType<typeof setInterval> | null = null;

  ngOnInit(): void {
    const start = () => {
      const bid = this.tenant.activeBranch()?.id ?? this.restApi.getDeviceBranchId();
      if (!bid) return;
      this.refresh(bid);
      this.sseCleanup = this.restApi.openBranchSse(
        bid,
        (ev) => {
          if (ev.type === 'kds_ticket_new' && this.soundOn()) {
            this.playNewTicketChime();
          }
          this.refresh(bid);
        },
        (live) => this.sseLive.set(live)
      );
      this.tickTimer = setInterval(() => this.tickOffset.update((v) => v + 1), 1000);
    };
    if (!this.tenant.loaded() && this.auth.isAuthenticated()) {
      this.tenant.loadContext().subscribe({ next: start, error: start });
    } else {
      start();
    }
  }

  ngOnDestroy(): void {
    this.sseCleanup?.();
    if (this.tickTimer) clearInterval(this.tickTimer);
  }

  private playNewTicketChime(): void {
    try {
      const ctx = new AudioContext();
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'triangle';
      osc.frequency.setValueAtTime(660, ctx.currentTime);
      osc.frequency.setValueAtTime(880, ctx.currentTime + 0.09);
      gain.gain.setValueAtTime(0.18, ctx.currentTime);
      gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.25);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start();
      osc.stop(ctx.currentTime + 0.26);
    } catch {
      // ignore audio autoplay restriction
    }
  }

  cycleLang(): void {
    const order: LangCode[] = ['az', 'ru', 'en'];
    const next = order[(order.indexOf(this.i18n.currentLang()) + 1) % order.length];
    this.i18n.setLang(next);
  }

  setStation(st: string): void {
    this.station.set(st);
    const bid = this.tenant.activeBranch()?.id ?? this.restApi.getDeviceBranchId();
    if (bid) this.refresh(bid);
  }

  refresh(branchId: string): void {
    this.restApi.getKdsTickets(branchId, this.station()).subscribe({
      next: (res) => {
        this.tickets.set(res.tickets);
        this.tickOffset.set(0);
      },
      error: () => undefined,
    });
  }

  batchActionLabel(tk: KdsTicket): { next: 'preparing' | 'ready' | 'served'; key: string } | null {
    if (tk.lines.length < 2) return null;
    if (tk.lines.some((l) => l.kds_status === 'queued')) {
      return { next: 'preparing', key: 'KDS.ALL_START' };
    }
    if (tk.lines.some((l) => l.kds_status === 'preparing')) {
      return { next: 'ready', key: 'KDS.ALL_READY' };
    }
    if (tk.lines.every((l) => l.kds_status === 'ready')) {
      return { next: 'served', key: 'KDS.ALL_SERVED' };
    }
    return null;
  }

  advanceAll(tk: KdsTicket, next: 'preparing' | 'ready' | 'served'): void {
    const from = next === 'preparing' ? 'queued' : next === 'ready' ? 'preparing' : 'ready';
    const targets = tk.lines.filter((l) => l.kds_status === from);
    if (targets.length === 0) return;
    const bid = this.tenant.activeBranch()?.id ?? this.restApi.getDeviceBranchId();
    forkJoin(targets.map((l) => this.restApi.updateKdsLineStatus(l.line_id, next))).subscribe({
      next: () => {
        if (bid) this.refresh(bid);
      },
      error: () => {
        if (bid) this.refresh(bid);
      },
    });
  }

  advance(lineId: string, next: 'preparing' | 'ready' | 'served'): void {
    const bid = this.tenant.activeBranch()?.id ?? this.restApi.getDeviceBranchId();
    this.restApi.updateKdsLineStatus(lineId, next).subscribe({
      next: () => {
        if (bid) this.refresh(bid);
      },
      error: () => undefined,
    });
  }

  stripQty(q: string): string {
    return q.includes('.') ? q.replace(/0+$/, '').replace(/\.$/, '') : q;
  }
}
