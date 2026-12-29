import { Component, EventEmitter, Input, OnDestroy, Output, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { TranslatePipe } from '@ngx-translate/core';

import { I18nService } from '../../core/i18n.service';
import { RestaurantApiService } from '../../core/restaurant-api.service';
import { VoiceOrderResponse } from '../../core/restaurant.models';

interface BrowserSpeechRecognition {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((ev: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null;
  onerror: (() => void) | null;
  onend: (() => void) | null;
  start(): void;
  stop(): void;
}

@Component({
  selector: 'mise-voice-order-modal',
  standalone: true,
  imports: [FormsModule, TranslatePipe],
  template: `
    <div class="vo-bg" (click)="close()"></div>
    <div class="vo-panel" role="dialog" data-testid="voice-order-modal">
      <div class="vo-head">
        <div>
          <h3>🎤 {{ 'TERM.VOICE_TITLE' | translate }}</h3>
          <span class="stub-chip">{{ 'AI.STUB_BADGE' | translate }}</span>
        </div>
        <button type="button" class="vo-close" (click)="close()">✕</button>
      </div>

      @if (speechSupported) {
        <button
          type="button"
          class="mic-btn"
          [class.listening]="listening()"
          (click)="toggleSpeech()"
          data-testid="voice-mic-btn"
        >
          {{ listening() ? ('TERM.VOICE_STOP' | translate) : ('TERM.VOICE_SPEAK' | translate) }}
        </button>
      }

      <div class="vo-samples">
        <button type="button" (click)="phrase = '3-cü masa, iki toyuq dönər lavaşda soğansız və iki ayran'">AZ: 3-cü masa, 2 toyuq dönər...</button>
        <button type="button" (click)="phrase = 'с собой два куриных донера острый с сыром и кола'">RU: С собой 2 донера + кола</button>
      </div>

      <textarea
        class="vo-input"
        rows="3"
        [(ngModel)]="phrase"
        [placeholder]="'TERM.VOICE_PLACEHOLDER' | translate"
        data-testid="voice-phrase-input"
      ></textarea>

      <button type="button" class="vo-parse-btn" [disabled]="busy()" (click)="parse()" data-testid="voice-parse-btn">
        {{ busy() ? ('COMMON.LOADING' | translate) : ('TERM.VOICE_PARSE' | translate) }}
      </button>

      @if (result(); as res) {
        <div class="vo-result" data-testid="voice-result">
          <div class="vr-meta">
            <span>{{ res.table_name || (res.order_type === 'takeaway' ? ('TERM.TAKEAWAY' | translate) : ('TERM.DINE_IN' | translate)) }}</span>
            <span class="vr-cnt">{{ res.lines.length }}</span>
          </div>
          @for (ln of res.lines; track $index) {
            <div class="vr-line">
              <div>
                <strong>{{ stripQty(ln.qty) }}× {{ ln.product_name }}</strong>
                @if (ln.modifier_names.length > 0) {
                  <div class="vr-mods">{{ ln.modifier_names.join(', ') }}</div>
                }
              </div>
              <span class="vr-price">{{ ln.unit_price }} ₼</span>
            </div>
          }
          <button type="button" class="vo-apply-btn" [disabled]="res.lines.length === 0" (click)="applied.emit(res)" data-testid="voice-apply-btn">
            {{ 'TERM.VOICE_APPLY' | translate }}
          </button>
        </div>
      }
    </div>
  `,
  styles: `
    .vo-bg { position: fixed; inset: 0; background: rgba(2,6,23,0.8); z-index: 98; }
    .vo-panel {
      position: fixed; left: 50%; top: 50%; transform: translate(-50%, -50%);
      width: min(440px, calc(100vw - 24px)); background: #0f172a; color: #f8fafc;
      border: 1px solid #334155; border-radius: 18px; padding: 18px; z-index: 99;
      display: flex; flex-direction: column; gap: 12px;
    }
    .vo-head { display: flex; justify-content: space-between; align-items: flex-start; gap: 8px; }
    .vo-head h3 { margin: 0 0 4px; font-size: 17px; color: #f8fafc; }
    .stub-chip { font-size: 11px; font-weight: 700; padding: 2px 8px; border-radius: 99px; background: #451a03; color: #fcd34d; border: 1px solid #b45309; }
    .vo-close { width: 36px; height: 36px; border-radius: 10px; border: 1px solid #334155; background: #1e293b; color: #e2e8f0; cursor: pointer; }
    .mic-btn { min-height: 48px; border-radius: 12px; border: 2px solid #2563eb; background: #172554; color: #dbeafe; font-size: 15px; font-weight: 800; cursor: pointer; }
    .mic-btn.listening { border-color: #ef4444; background: #7f1d1d; color: #fee2e2; animation: micPulse 1.2s ease-in-out infinite; }
    @keyframes micPulse { 0%, 100% { box-shadow: 0 0 0 0 rgba(239,68,68,0.5); } 50% { box-shadow: 0 0 0 8px rgba(239,68,68,0); } }
    .vo-samples { display: flex; flex-direction: column; gap: 6px; }
    .vo-samples button { text-align: left; padding: 8px 10px; border-radius: 10px; border: 1px dashed #475569; background: #172033; color: #cbd5e1; font-size: 12px; cursor: pointer; }
    .vo-input { width: 100%; border-radius: 12px; border: 1px solid #475569; background: #0b1120; color: #f8fafc; padding: 10px 12px; font-size: 14px; box-sizing: border-box; resize: none; }
    .vo-parse-btn { min-height: 46px; border-radius: 12px; border: none; background: #2563eb; color: #fff; font-weight: 700; font-size: 15px; cursor: pointer; }
    .vo-result { display: flex; flex-direction: column; gap: 8px; padding: 12px; border-radius: 12px; background: #1e293b; }
    .vr-meta { display: flex; justify-content: space-between; font-size: 12.5px; color: #6ee7b7; font-weight: 700; }
    .vr-line { display: flex; justify-content: space-between; align-items: center; gap: 8px; font-size: 13.5px; }
    .vr-mods { font-size: 11.5px; color: #94a3b8; }
    .vr-price { font-family: 'IBM Plex Mono', monospace; }
    .vo-apply-btn { min-height: 48px; border-radius: 12px; border: none; background: #10b981; color: #052e16; font-weight: 800; font-size: 15px; cursor: pointer; }
  `,
})
export class VoiceOrderModalComponent implements OnDestroy {
  private readonly restApi = inject(RestaurantApiService);
  private readonly i18n = inject(I18nService);
  @Input({ required: true }) branchId!: string;
  @Output() applied = new EventEmitter<VoiceOrderResponse>();
  @Output() cancelled = new EventEmitter<void>();

  private recognition: BrowserSpeechRecognition | null = null;
  readonly speechSupported =
    typeof window !== 'undefined' &&
    Boolean(
      (window as unknown as { SpeechRecognition?: unknown; webkitSpeechRecognition?: unknown }).SpeechRecognition ||
        (window as unknown as { SpeechRecognition?: unknown; webkitSpeechRecognition?: unknown }).webkitSpeechRecognition
    );

  phrase = '3-cü masa, iki toyuq dönər lavaşda soğansız və iki ayran';
  readonly listening = signal(false);
  readonly busy = signal(false);
  readonly result = signal<VoiceOrderResponse | null>(null);

  ngOnDestroy(): void {
    this.stopSpeech();
  }

  close(): void {
    this.stopSpeech();
    this.cancelled.emit();
  }

  toggleSpeech(): void {
    if (this.listening()) {
      this.stopSpeech();
      return;
    }
    const w = window as unknown as {
      SpeechRecognition?: new () => BrowserSpeechRecognition;
      webkitSpeechRecognition?: new () => BrowserSpeechRecognition;
    };
    const Ctor = w.SpeechRecognition ?? w.webkitSpeechRecognition;
    if (!Ctor) return;
    try {
      const rec = new Ctor();
      const lang = this.i18n.currentLang();
      rec.lang = lang === 'az' ? 'az-AZ' : lang === 'en' ? 'en-US' : 'ru-RU';
      rec.interimResults = true;
      rec.continuous = false;
      rec.onresult = (ev) => {
        const parts: string[] = [];
        for (let i = 0; i < ev.results.length; i++) {
          parts.push(ev.results[i][0].transcript);
        }
        this.phrase = parts.join(' ').trim();
      };
      rec.onerror = () => this.listening.set(false);
      rec.onend = () => {
        this.listening.set(false);
        if (this.phrase.trim()) this.parse();
      };
      this.recognition = rec;
      this.listening.set(true);
      rec.start();
    } catch {
      this.listening.set(false);
    }
  }

  private stopSpeech(): void {
    try {
      this.recognition?.stop();
    } catch {
      // ignore
    }
    this.recognition = null;
    this.listening.set(false);
  }

  parse(): void {
    this.busy.set(true);
    this.restApi.voiceOrder({ branch_id: this.branchId, text_hint: this.phrase }).subscribe({
      next: (res) => {
        this.result.set(res);
        this.busy.set(false);
      },
      error: () => this.busy.set(false),
    });
  }

  stripQty(q: string): string {
    return q.includes('.') ? q.replace(/0+$/, '').replace(/\.$/, '') : q;
  }
}
