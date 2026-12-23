// The system's file and folder dialogs, one at a time: on Linux a second press opened a second
// GTK dialog behind the first (user test).

import { open, type OpenDialogOptions } from "@tauri-apps/plugin-dialog";

let showing = false;

/** What `show` answers, or `null` at once while another dialog is still open. */
export async function oneDialog<T>(show: () => Promise<T>): Promise<T | null> {
  if (showing) return null;
  showing = true;
  try {
    return await show();
  } finally {
    showing = false;
  }
}

export const pick = (options: OpenDialogOptions) => oneDialog(() => open(options));
