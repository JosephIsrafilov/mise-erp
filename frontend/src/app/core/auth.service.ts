import { HttpClient, HttpHeaders } from '@angular/common/http';
import { Injectable, computed, inject, signal } from '@angular/core';
import { Router } from '@angular/router';
import { Observable, tap } from 'rxjs';

import { I18nService } from './i18n.service';
import { LangCode, MembershipSummary, UserProfile } from './models';
import { TenantService } from './tenant.service';

const ACCESS_KEY = 'mise_access_token';
const REFRESH_KEY = 'mise_refresh_token';
const USER_KEY = 'mise_user';

interface LoginResponse {
  access: string;
  refresh: string;
  user: UserProfile;
}

interface MeResponse {
  user: UserProfile;
  memberships: MembershipSummary[];
}

@Injectable({ providedIn: 'root' })
export class AuthService {
  private readonly http = inject(HttpClient);
  private readonly router = inject(Router);
  private readonly i18n = inject(I18nService);
  private readonly tenant = inject(TenantService);

  readonly accessToken = signal<string | null>(localStorage.getItem(ACCESS_KEY));
  readonly refreshToken = signal<string | null>(localStorage.getItem(REFRESH_KEY));
  readonly currentUser = signal<UserProfile | null>(this.readStoredUser());
  readonly isAuthenticated = computed(() => Boolean(this.accessToken()));
  /** Monotonic counter bumped on every login/clearSession to invalidate stale in-flight auth/tenant requests. */
  readonly sessionVersion = signal(0);

  private readStoredUser(): UserProfile | null {
    const raw = localStorage.getItem(USER_KEY);
    if (!raw) return null;
    try {
      return JSON.parse(raw) as UserProfile;
    } catch {
      return null;
    }
  }

  login(email: string, password: string): Observable<LoginResponse> {
    return this.http.post<LoginResponse>('/api/v1/auth/login/', { email, password }).pipe(
      tap((res) => {
        // Always reset tenant scope before activating a new user session so stale
        // company/branch IDs or late context responses from a previous user cannot leak.
        this.tenant.reset();
        this.sessionVersion.update((v) => v + 1);
        this.accessToken.set(res.access);
        this.refreshToken.set(res.refresh);
        this.currentUser.set(res.user);
        localStorage.setItem(ACCESS_KEY, res.access);
        localStorage.setItem(REFRESH_KEY, res.refresh);
        localStorage.setItem(USER_KEY, JSON.stringify(res.user));
        if (res.user.preferred_language) {
          this.i18n.setLang(res.user.preferred_language);
        }
      })
    );
  }

  refresh(): Observable<{ access: string; refresh?: string }> {
    const rt = this.refreshToken();
    const ver = this.sessionVersion();
    return this.http.post<{ access: string; refresh?: string }>('/api/v1/auth/refresh/', { refresh: rt }).pipe(
      tap((res) => {
        if (this.sessionVersion() !== ver) return;
        this.accessToken.set(res.access);
        localStorage.setItem(ACCESS_KEY, res.access);
        if (res.refresh) {
          this.refreshToken.set(res.refresh);
          localStorage.setItem(REFRESH_KEY, res.refresh);
        }
      })
    );
  }

  fetchMe(): Observable<MeResponse> {
    const ver = this.sessionVersion();
    return this.http.get<MeResponse>('/api/v1/auth/me/').pipe(
      tap((res) => {
        if (this.sessionVersion() !== ver) return;
        this.currentUser.set(res.user);
        localStorage.setItem(USER_KEY, JSON.stringify(res.user));
      })
    );
  }

  updateProfile(payload: { full_name?: string; preferred_language?: LangCode }): Observable<MeResponse> {
    const ver = this.sessionVersion();
    return this.http.patch<MeResponse>('/api/v1/auth/me/', payload).pipe(
      tap((res) => {
        if (this.sessionVersion() !== ver) return;
        this.currentUser.set(res.user);
        localStorage.setItem(USER_KEY, JSON.stringify(res.user));
        if (res.user.preferred_language) {
          this.i18n.setLang(res.user.preferred_language);
        }
      })
    );
  }

  changePassword(currentPassword: string, newPassword: string): Observable<{ status: string }> {
    return this.http.post<{ status: string }>('/api/v1/auth/change-password/', {
      current_password: currentPassword,
      new_password: newPassword,
    });
  }

  logout(): void {
    const rt = this.refreshToken();
    const at = this.accessToken();
    this.clearSession();
    if (rt && at) {
      const headers = new HttpHeaders({ Authorization: `Bearer ${at}` });
      this.http
        .post('/api/v1/auth/logout/', { refresh: rt }, { headers })
        .subscribe({ error: () => undefined });
    }
    void this.router.navigate(['/login']);
  }

  clearSession(): void {
    this.sessionVersion.update((v) => v + 1);
    this.accessToken.set(null);
    this.refreshToken.set(null);
    this.currentUser.set(null);
    localStorage.removeItem(ACCESS_KEY);
    localStorage.removeItem(REFRESH_KEY);
    localStorage.removeItem(USER_KEY);
    this.tenant.reset();
  }
}
