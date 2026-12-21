// `Intl.DateTimeFormat`, the one part of `Intl` a worker has. It formats in English, in
// the device's time zone or in UTC, and with the hour cycle the device is set to. The
// guest has no data for another language or another time zone.
(() => {
  const host = globalThis.__host;
  const deviceZone = host.timeZone;
  const deviceHour12 = host.hour12;

  const MONTHS = [
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
  ];
  const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
  const UTC_NAMES = ["utc", "etc/utc", "gmt", "etc/gmt"];
  const NUMBER = ["numeric", "2-digit"];
  const NAME = ["long", "short", "narrow"];
  const WIDTHS = {
    weekday: NAME,
    year: NUMBER,
    month: [...NUMBER, ...NAME],
    day: NUMBER,
    hour: NUMBER,
    minute: NUMBER,
    second: NUMBER,
  };
  const STYLES = ["full", "long", "medium", "short"];
  const DATE_STYLES = {
    full: { weekday: "long", year: "numeric", month: "long", day: "numeric" },
    long: { year: "numeric", month: "long", day: "numeric" },
    medium: { year: "numeric", month: "short", day: "numeric" },
    short: { year: "2-digit", month: "numeric", day: "numeric" },
  };
  const SECONDS = { hour: "numeric", minute: "2-digit", second: "2-digit" };
  const TIME_STYLES = { full: SECONDS, long: SECONDS, medium: SECONDS, short: { hour: "numeric", minute: "2-digit" } };

  const choice = (options, name, allowed) => {
    if (options[name] === undefined) return undefined;
    const chosen = String(options[name]);
    if (!allowed.includes(chosen)) throw new RangeError(`${chosen} is not a value of ${name}`);
    return chosen;
  };

  const zoneOf = (requested) => {
    if (requested === undefined) return { timeZone: deviceZone, utc: false };
    const name = String(requested).toLowerCase();
    if (UTC_NAMES.includes(name)) return { timeZone: "UTC", utc: true };
    if (name === deviceZone.toLowerCase()) return { timeZone: deviceZone, utc: false };
    throw new RangeError(`${requested} is not a time zone a worker has, which are ${deviceZone} and UTC`);
  };

  const resolve = (options) => {
    const dateStyle = choice(options, "dateStyle", STYLES);
    const timeStyle = choice(options, "timeStyle", STYLES);
    const fields = {};
    for (const [name, allowed] of Object.entries(WIDTHS)) {
      const width = choice(options, name, allowed);
      if (width !== undefined) fields[name] = width;
    }
    const styled = dateStyle !== undefined || timeStyle !== undefined;
    if (styled && Object.keys(fields).length > 0) {
      throw new TypeError("dateStyle and timeStyle cannot be combined with single fields");
    }
    if (styled) Object.assign(fields, DATE_STYLES[dateStyle], TIME_STYLES[timeStyle]);
    else if (Object.keys(fields).length === 0) Object.assign(fields, { year: "numeric", month: "numeric", day: "numeric" });

    const cycle = choice(options, "hourCycle", ["h11", "h12", "h23", "h24"]);
    let hour12 = deviceHour12;
    if (options.hour12 !== undefined) hour12 = Boolean(options.hour12);
    else if (cycle !== undefined) hour12 = cycle === "h11" || cycle === "h12";
    return { fields, styles: styled ? { dateStyle, timeStyle } : null, hour12, ...zoneOf(options.timeZone) };
  };

  const twoDigits = (value) => String(value % 100).padStart(2, "0");
  const number = (value, width) => (width === "2-digit" ? twoDigits(value) : String(value));
  const named = (name, width) => (width === "long" ? name : width === "short" ? name.slice(0, 3) : name[0]);

  // Each part with the text that separates it from the part before it.
  const dateParts = (fields, read) => {
    const monthIsNamed = NAME.includes(fields.month);
    const parts = [];
    if (fields.weekday) parts.push(["weekday", named(WEEKDAYS[read("Day")], fields.weekday), ""]);
    if (fields.month) {
      const month = read("Month");
      const text = monthIsNamed ? named(MONTHS[month], fields.month) : number(month + 1, fields.month);
      parts.push(["month", text, ", "]);
    }
    if (fields.day) parts.push(["day", number(read("Date"), fields.day), monthIsNamed ? " " : "/"]);
    if (fields.year) {
      const separator = !monthIsNamed ? "/" : fields.day ? ", " : " ";
      parts.push(["year", number(read("FullYear"), fields.year), fields.month || fields.day ? separator : ", "]);
    }
    return parts;
  };

  const timeParts = (fields, read, hour12) => {
    const parts = [];
    if (fields.hour) {
      const hour = read("Hours");
      parts.push(["hour", hour12 ? number(hour % 12 || 12, fields.hour) : twoDigits(hour), ""]);
    }
    for (const [name, getter] of [["minute", "Minutes"], ["second", "Seconds"]]) {
      if (!fields[name]) continue;
      const value = read(getter);
      parts.push([name, parts.length > 0 ? twoDigits(value) : number(value, fields[name]), ":"]);
    }
    if (fields.hour && hour12) parts.push(["dayPeriod", read("Hours") < 12 ? "AM" : "PM", " "]);
    return parts;
  };

  const partsOf = ({ fields, hour12, utc }, value) => {
    const moment = value === undefined ? new Date() : new Date(value);
    if (Number.isNaN(moment.getTime())) throw new RangeError("Invalid time value");
    const read = (name) => moment[`get${utc ? "UTC" : ""}${name}`]();
    const date = dateParts(fields, read);
    const time = timeParts(fields, read, hour12);
    if (date.length > 0 && time.length > 0) time[0][2] = ", ";
    const parts = [];
    for (const [type, text, separator] of [...date, ...time]) {
      if (parts.length > 0) parts.push({ type: "literal", value: separator });
      parts.push({ type, value: text });
    }
    return parts;
  };

  class DateTimeFormat {
    #resolved;
    #format;
    constructor(locales, options) {
      this.#resolved = resolve(options === undefined ? {} : Object(options));
    }
    // A getter, as in the standard, so that `format` can be passed on without its object.
    get format() {
      this.#format ??= (value) => this.formatToParts(value).map((part) => part.value).join("");
      return this.#format;
    }
    formatToParts(value) {
      return partsOf(this.#resolved, value);
    }
    resolvedOptions() {
      const { fields, styles, hour12, timeZone } = this.#resolved;
      const hours = fields.hour ? { hourCycle: hour12 ? "h12" : "h23", hour12 } : {};
      const shown = styles ? Object.fromEntries(Object.entries(styles).filter(([, style]) => style)) : fields;
      return { locale: "en-US", calendar: "gregory", numberingSystem: "latn", timeZone, ...hours, ...shown };
    }
    static supportedLocalesOf(locales) {
      return [].concat(locales ?? []).map(String).filter((tag) => /^en(-|$)/i.test(tag));
    }
    get [Symbol.toStringTag]() {
      return "Intl.DateTimeFormat";
    }
  }

  // The standard lets a script call `Intl.DateTimeFormat()` without `new`.
  const callable = new Proxy(DateTimeFormat, { apply: (target, _receiver, args) => new target(...args) });
  const intl = { DateTimeFormat: callable, [Symbol.toStringTag]: "Intl" };
  Object.defineProperty(globalThis, "Intl", { value: intl, writable: true, configurable: true });
})();
