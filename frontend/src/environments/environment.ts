export interface AppEnvironment {
  /** Demo hints and credentials legend on login screen are hidden unless explicitly enabled. */
  demoMode: boolean;
}

export const environment: AppEnvironment = {
  demoMode: false,
};
