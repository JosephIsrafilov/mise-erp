import {
  Component,
  ElementRef,
  EventEmitter,
  HostListener,
  Input,
  OnDestroy,
  OnInit,
  Output,
  ViewChild,
} from '@angular/core';
import { LucideTriangleAlert, LucideX } from '@lucide/angular';
import { TranslatePipe } from '@ngx-translate/core';

@Component({
  selector: 'mise-confirm-dialog',
  standalone: true,
  imports: [TranslatePipe, LucideTriangleAlert, LucideX],
  template: `
    <div
      class="confirm-backdrop"
      role="dialog"
      aria-modal="true"
      [attr.aria-label]="title"
      data-testid="confirm-dialog"
      (click)="cancel.emit()"
    >
      <div class="confirm-box" (click)="$event.stopPropagation()">
        <div class="confirm-head">
          <div class="confirm-title-row">
            <span class="confirm-icon" [class.danger]="danger">
              <svg lucideTriangleAlert [size]="18"></svg>
            </span>
            <h2>{{ title }}</h2>
          </div>
          <button
            type="button"
            class="mise-btn mise-btn-ghost erp-btn-sm"
            [attr.aria-label]="'COMMON.CLOSE' | translate"
            (click)="cancel.emit()"
          >
            <svg lucideX [size]="16"></svg>
          </button>
        </div>

        <div class="confirm-body">
          <p class="confirm-desc">{{ message }}</p>
          @if (details.length) {
            <dl class="confirm-details">
              @for (item of details; track item.label) {
                <div class="detail-row">
                  <dt>{{ item.label }}</dt>
                  <dd class="tabular">{{ item.value }}</dd>
                </div>
              }
            </dl>
          }
        </div>

        <div class="confirm-foot">
          <button
            type="button"
            class="mise-btn mise-btn-secondary erp-btn-sm"
            data-testid="confirm-cancel"
            [disabled]="busy"
            (click)="cancel.emit()"
          >
            {{ cancelLabel || ('COMMON.CANCEL' | translate) }}
          </button>
          <button
            #confirmBtn
            type="button"
            class="mise-btn erp-btn-sm"
            [class.mise-btn-danger]="danger"
            [class.mise-btn-primary]="!danger"
            data-testid="confirm-accept"
            [disabled]="busy"
            (click)="confirm.emit()"
          >
            {{ confirmLabel }}
          </button>
        </div>
      </div>
    </div>
  `,
  styles: `
    .confirm-backdrop {
      position: fixed;
      inset: 0;
      z-index: 80;
      background: rgba(18, 25, 35, 0.44);
      display: grid;
      place-items: center;
      padding: 16px;
    }

    .confirm-box {
      width: min(440px, 100%);
      background: var(--bg-surface);
      border: 1px solid var(--border-subtle);
      border-radius: var(--radius-md);
      box-shadow: var(--shadow-overlay);
      overflow: hidden;
    }

    .confirm-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      padding: 16px 20px 12px;
      border-bottom: 1px solid var(--border-subtle);
    }

    .confirm-title-row {
      display: flex;
      align-items: center;
      gap: 10px;
      min-width: 0;
    }

    .confirm-icon {
      width: 32px;
      height: 32px;
      border-radius: 8px;
      display: grid;
      place-items: center;
      background: var(--accent-warm-soft);
      color: var(--accent-warm);
      flex-shrink: 0;
    }

    .confirm-icon.danger {
      background: var(--accent-danger-soft);
      color: var(--accent-danger);
    }

    .confirm-body {
      padding: 16px 20px;
      display: flex;
      flex-direction: column;
      gap: 12px;
    }

    .confirm-desc {
      margin: 0;
      font-size: 14px;
      line-height: 20px;
      color: var(--text-primary);
    }

    .confirm-details {
      margin: 0;
      padding: 12px;
      border-radius: var(--radius-sm);
      background: var(--bg-canvas);
      border: 1px solid var(--border-subtle);
      display: flex;
      flex-direction: column;
      gap: 8px;
    }

    .detail-row {
      display: flex;
      justify-content: space-between;
      gap: 12px;
      font-size: 13px;
    }

    dt {
      color: var(--text-secondary);
    }

    dd {
      margin: 0;
      font-weight: 600;
      color: var(--text-primary);
      text-align: right;
    }

    .confirm-foot {
      display: flex;
      justify-content: flex-end;
      gap: 8px;
      padding: 12px 20px;
      border-top: 1px solid var(--border-subtle);
      background: var(--bg-surface-subtle);
    }
  `,
})
export class ConfirmDialogComponent implements OnInit, OnDestroy {
  @Input() title = '';
  @Input() message = '';
  @Input() confirmLabel = '';
  @Input() cancelLabel = '';
  @Input() danger = false;
  @Input() busy = false;
  @Input() details: Array<{ label: string; value: string }> = [];

  @Output() confirm = new EventEmitter<void>();
  @Output() cancel = new EventEmitter<void>();

  @ViewChild('confirmBtn') private confirmBtn?: ElementRef<HTMLButtonElement>;
  private prevFocused: HTMLElement | null = null;

  ngOnInit(): void {
    this.prevFocused = document.activeElement as HTMLElement | null;
    queueMicrotask(() => this.confirmBtn?.nativeElement.focus());
  }

  ngOnDestroy(): void {
    this.prevFocused?.focus?.();
  }

  @HostListener('document:keydown.escape', ['$event'])
  onEsc(event: Event): void {
    event.stopPropagation();
    if (!this.busy) this.cancel.emit();
  }
}
