// When a local history entry was made: "Hari ini 12.41", "Kemarin 19.02" or "27 November
// 2026 12.41". History entries carry no outlet offset (9.5 keeps them to { t, n, total, at }),
// so the phone's own time zone is used: the phone was where the order was made. Pure module.

import { businessDate, hhmm, longDate } from "../../ui/js/format.js";
import { fmt } from "./text.js";

/** The device's UTC offset in minutes at `ms`. */
export const deviceOffset = (ms) => -new Date(ms).getTimezoneOffset();

/** Day word and clock for `at`, relative to `nowMs`; `copy` has `today` and `yesterday`. */
export function when(at, nowMs, copy) {
  const off = deviceOffset(at);
  const day = businessDate(at, off);
  const jam = hhmm(at, off);
  if (day === businessDate(nowMs, off)) return fmt(copy.today, { jam });
  if (day === businessDate(nowMs - 86400000, off)) return fmt(copy.yesterday, { jam });
  return `${longDate(at, off).replace(/^[^,]*, /, "")} ${jam}`;
}
