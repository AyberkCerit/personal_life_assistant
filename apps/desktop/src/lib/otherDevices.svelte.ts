// MOB-VLT-006: the other PLA devices that use the vault while sync is off, for the warning the phone
// and the computer show.
import { api, type OtherDevice } from "./api";

/** The devices' names, comma-separated; a device known only by its sync folder is `unknown`. */
export function deviceNames(devices: OtherDevice[], unknown: string): string {
  return devices.map((d) => d.name.trim() || unknown).join(", ");
}

/**
 * The devices to warn about and the user's three answers; a saved answer ends the warning for good
 * (`answered` hears it), one that could not be saved leaves it and tells `failed` why.
 */
export function otherDeviceWarning(failed: (e: unknown) => void, answered: () => void = () => {}) {
  let devices = $state<OtherDevice[]>([]);
  let busy = $state(false);

  async function save(answer: () => Promise<unknown>) {
    busy = true;
    try {
      await answer();
      devices = [];
      answered();
    } catch (e) {
      failed(e);
    } finally {
      busy = false;
    }
  }

  return {
    get devices() {
      return devices;
    },
    get busy() {
      return busy;
    },
    /** Asks again: a device may have joined since. */
    async read() {
      try {
        devices = await api.otherDevices();
      } catch (e) {
        failed(e);
      }
    },
    sync: () => save(() => api.syncSet(true)),
    notesOnly: () => save(() => api.setNotesOnly(true)),
    goOn: () => save(() => api.setNotesOnly(false)),
  };
}
