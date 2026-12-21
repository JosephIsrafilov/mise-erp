import { HttpErrorResponse, HttpInterceptorFn } from '@angular/common/http';
import { inject } from '@angular/core';
import { catchError, switchMap, throwError } from 'rxjs';

import { AuthService } from './auth.service';

export const authInterceptor: HttpInterceptorFn = (req, next) => {
  const auth = inject(AuthService);
  const isAuthEndpoint =
    req.url.includes('/api/v1/auth/login/') ||
    req.url.includes('/api/v1/auth/refresh/') ||
    req.url.includes('/api/v1/auth/logout/');
  const reqSessionVersion = auth.sessionVersion();
  const token = auth.accessToken();

  const authReq =
    token && !isAuthEndpoint && !req.headers.has('Authorization')
      ? req.clone({ setHeaders: { Authorization: `Bearer ${token}` } })
      : req;

  return next(authReq).pipe(
    catchError((err: HttpErrorResponse) => {
      if (
        err.status === 401 &&
        !isAuthEndpoint &&
        auth.sessionVersion() === reqSessionVersion &&
        auth.refreshToken()
      ) {
        return auth.refresh().pipe(
          switchMap((res) => {
            if (auth.sessionVersion() !== reqSessionVersion) {
              return throwError(() => err);
            }
            return next(req.clone({ setHeaders: { Authorization: `Bearer ${res.access}` } }));
          }),
          catchError((refreshErr) => {
            if (auth.sessionVersion() === reqSessionVersion) {
              auth.clearSession();
            }
            return throwError(() => refreshErr);
          })
        );
      }
      return throwError(() => err);
    })
  );
};
