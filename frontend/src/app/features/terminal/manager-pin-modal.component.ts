import { Component, EventEmitter, Input, Output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslatePipe } from '@ngx-translate/core';

@Component({
  selector: 'mise-manager-pin-modal',
  standalone: true,
  imports: [FormsModule, TranslatePipe],
  template: `
    <div class="mp-bg" (click)="cancelled.emit()"></div>
    <div class="mp-card" role="dialog" data-testid="manager-pin-modal">
      <h3>{{ 'TERM.MGR_OVERRIDE_TITLE' | translate }}</h3>
      <p class="mp-sub">{{ 'TERM.MGR_OVERRIDE_SUB' | translate }}</p>
      <input
        class="mp-inp"
        type="text"
        [(ngModel)]="reason"
        [placeholder]="'TERM.VOID_REASON' | translate"
        data-testid="mgr-void-reason"
      />
      <div class="mp-dots">{{ '•'.repeat(pin().length) }}{{ '○'.repeat(Math.max(0, 4 - pin().length)) }}</div>
      <div class="mp-pad">
        @for (k of ['1','2','3','4','5','6','7','8','9','C','0','OK']; track k) {
          <button
            type="button"
            class="mp-key"
            [class.mp-ok]="k === 'OK'"
            (click)="press(k)"
            [attr.data-testid]="'mgr-key-' + k"
          >{{ k }}</button>
        }
      </div>
      @if (errorMsg) {
        <div class="mp-err">{{ errorMsg }}</div>
      }
      <button type="button" class="mp-cancel" (click)="cancelled.emit()">{{ 'COMMON.CANCEL' | translate }}</button>
    </div>
  `,
  styles: `
    .mp-bg { position: fixed; inset: 0; background: rgba(2,6,23,0.8); z-index: 100; }
    .mp-card {
      position: fixed; left: 50%; top: 50%; transform: translate(-50%, -50%);
      width: min(340px, calc(100vw - 24px)); background: #0f172a; color: #f8fafc;
      border: 1px solid #334155; border-radius: 18px; padding: 18px; z-index: 101;
      display: flex; flex-direction: column; gap: 10px;
    }
    .mp-card h3 { margin: 0; font-size: 17px; color: #f8fafc; }
    .mp-sub { margin: 0; font-size: 12.5px; color: #94a3b8; }
    .mp-inp { min-height: 42px; border-radius: 10px; border: 1px solid #334155; background: #1e293b; color: #fff; padding: 0 12px; }
    .mp-dots { text-align: center; font-size: 24px; letter-spacing: 10px; padding: 6px 0; color: #34d399; }
    .mp-pad { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; }
    .mp-key { min-height: 50px; border-radius: 12px; border: 1px solid #334155; background: #1e293b; color: #f8fafc; font-size: 18px; font-weight: 700; cursor: pointer; }
    .mp-ok { background: #0e7c66; border-color: #10b981; }
    .mp-err { color: #fca5a5; font-size: 12.5px; text-align: center; }
    .mp-cancel { min-height: 38px; border-radius: 10px; border: none; background: transparent; color: #94a3b8; cursor: pointer; }
  `,
})
export class ManagerPinModalComponent {
  @Input() errorMsg = '';
  @Output() confirmed = new EventEmitter<{ pin: string; reason: string }>();
  @Output() cancelled = new EventEmitter<void>();

  readonly pin = signal('');
  readonly Math = Math;
  reason = '';

  press(k: string): void {
    if (k === 'C') {
      this.pin.set('');
    } else if (k === 'OK') {
      if (this.pin().length >= 4) {
        this.confirmed.emit({ pin: this.pin(), reason: this.reason.trim() });
      }
    } else if (this.pin().length < 6) {
      this.pin.update((v) => v + k);
    }
  }
}
