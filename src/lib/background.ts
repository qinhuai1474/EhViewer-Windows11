import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { createActivity } from "./activity";

// One subscription for the lifetime of the main WebView, independent of route.
const activity = createActivity(fn => {
  const timer = window.setTimeout(fn, 3000);
  return () => window.clearTimeout(timer);
});
export const isBackground = activity.hidden;
export const useBackground = () => useSyncExternalStore(activity.subscribe, activity.hidden);
export const useIdle = () => useSyncExternalStore(activity.subscribe, activity.idle);

let nativeHidden = false;
let revision = 0;
const sync = () => activity.update(nativeHidden || document.hidden);
document.addEventListener("visibilitychange", sync);
sync();

void listen<boolean>("window-background", ({ payload }) => {
  revision++;
  nativeHidden = payload;
  sync();
}).then(async () => {
  const initial = await invoke<boolean>("window_background");
  if (revision === 0) {
    nativeHidden = initial === true;
    sync();
  }
}).catch(() => { /* Browser-only fixtures use document visibility. */ });
