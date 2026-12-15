import { apiToken, createClient } from "./api/index.js";

const KEY = "golden-todo.token";

/** The API token, kept in the browser between visits. */
export const tokenStore = {
  get: () => localStorage.getItem(KEY),
  set: (token: string) => localStorage.setItem(KEY, token),
  clear: () => localStorage.removeItem(KEY),
};

/** The one client of the todo API, through Vite's proxy at /api. */
export const api = createClient({
  baseUrl: new URL("/api/", location.origin),
  signIn: apiToken(tokenStore),
  onSignedOut: () => {
    tokenStore.clear();
    window.dispatchEvent(new Event("signed-out"));
  },
});
