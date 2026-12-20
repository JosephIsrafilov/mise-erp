import { Injectable, inject, signal } from '@angular/core';
import { TranslateService } from '@ngx-translate/core';

import { LangCode, LocalizedText } from './models';

const STORAGE_KEY = 'mise_lang';

@Injectable({ providedIn: 'root' })
export class I18nService {
  private readonly translate = inject(TranslateService);
  readonly currentLang = signal<LangCode>(this.readInitialLang());

  constructor() {
    const lang = this.currentLang();
    this.translate.use(lang);
    this.applyDocumentLang(lang);
  }

  private readInitialLang(): LangCode {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved === 'ru' || saved === 'az' || saved === 'en') {
      return saved;
    }
    return 'ru';
  }

  private applyDocumentLang(lang: LangCode): void {
    document.documentElement.lang = lang;
  }

  setLang(lang: LangCode): void {
    this.currentLang.set(lang);
    localStorage.setItem(STORAGE_KEY, lang);
    this.translate.use(lang);
    this.applyDocumentLang(lang);
  }

  pick(map: Partial<LocalizedText> | null | undefined, fallback = ''): string {
    if (!map) return fallback;
    const lang = this.currentLang();
    return map[lang] || map['ru'] || map['en'] || map['az'] || fallback;
  }
}
