import { inject } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';

import { AuthService } from './auth.service';
import { DEVICE_TOKEN_KEY } from './restaurant-api.service';

/** Allows access to fullscreen /terminal and /kds either via active JWT session or a paired device PIN lock screen. */
export const terminalOrAuthGuard: CanActivateFn = () => {
  const auth = inject(AuthService);
  const router = inject(Router);
  if (auth.isAuthenticated() || localStorage.getItem(DEVICE_TOKEN_KEY)) {
    return true;
  }
  return router.createUrlTree(['/login']);
};
