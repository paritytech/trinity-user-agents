// `Intl.DateTimeFormat`, the one part of `Intl` a worker has, and the `Date` methods that
// format with it. It formats in English, in the device's time zone or in UTC, and with
// the hour cycle the device is set to. The guest has no data for another language or
// another time zone. What it cannot write as a browser would, it refuses.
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
  const ZONE_NAMES = ["short", "long", "shortOffset", "longOffset", "shortGeneric", "longGeneric"];
  const DATE_FIELDS = ["weekday", "year", "month", "day"];
  const TIME_FIELDS = ["hour", "minute", "second"];
  const UNAVAILABLE = ["era", "dayPeriod", "fractionalSecondDigits"];
  const STYLES = ["full", "long", "medium", "short"];
  const DATE_STYLES = {
    full: { weekday: "long", year: "numeric", month: "long", day: "numeric" },
    long: { year: "numeric", month: "long", day: "numeric" },
    medium: { year: "numeric", month: "short", day: "numeric" },
    short: { year: "2-digit", month: "numeric", day: "numeric" },
  };
  const DATE = { year: "numeric", month: "numeric", day: "numeric" };
  const SECONDS = { hour: "numeric", minute: "2-digit", second: "2-digit" };
  const TIME_STYLES = {
    full: { ...SECONDS, timeZoneName: "long" },
    long: { ...SECONDS, timeZoneName: "short" },
    medium: SECONDS,
    short: { hour: "numeric", minute: "2-digit" },
  };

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
    for (const name of UNAVAILABLE) {
      if (options[name] !== undefined) throw new RangeError(`a worker's Intl.DateTimeFormat has no ${name}`);
    }
    choice(options, "calendar", ["gregory"]);
    choice(options, "numberingSystem", ["latn"]);
    const dateStyle = choice(options, "dateStyle", STYLES);
    const timeStyle = choice(options, "timeStyle", STYLES);
    const fields = {};
    for (const [name, allowed] of Object.entries({ ...WIDTHS, timeZoneName: ZONE_NAMES })) {
      const width = choice(options, name, allowed);
      if (width !== undefined) fields[name] = width;
    }
    const styled = dateStyle !== undefined || timeStyle !== undefined;
    if (styled && Object.keys(fields).length > 0) {
      throw new TypeError("dateStyle and timeStyle cannot be combined with single fields");
    }
    if (styled) Object.assign(fields, DATE_STYLES[dateStyle], TIME_STYLES[timeStyle]);
    else if (Object.keys(fields).length === 0) Object.assign(fields, DATE);

    let hourCycle = choice(options, "hourCycle", ["h11", "h12", "h23", "h24"]) ?? (deviceHour12 ? "h12" : "h23");
    if (options.hour12 !== undefined) hourCycle = options.hour12 ? "h12" : "h23";
    return { fields, styles: styled ? { dateStyle, timeStyle } : null, hourCycle, ...zoneOf(options.timeZone) };
  };

  const twoDigits = (value) => String(Math.abs(value) % 100).padStart(2, "0");
  const number = (value, width) => (width === "2-digit" ? twoDigits(value) : String(value));
  const named = (name, width) => (width === "long" ? name : width === "short" ? name.slice(0, 3) : name[0]);

  // Each part with the text that separates it from the part before it.
  const dateParts = (fields, read) => {
    const monthIsNamed = NAME.includes(fields.month);
    const parts = [];
    if (fields.weekday) parts.push(["weekday", named(WEEKDAYS[read("Day")], fields.weekday), ""]);
    if (fields.weekday && fields.day && !fields.month && !fields.year) {
      return [["day", number(read("Date"), fields.day), ""], [...parts[0].slice(0, 2), " "]];
    }
    if (fields.month) {
      const month = read("Month");
      const text = monthIsNamed ? named(MONTHS[month], fields.month) : number(month + 1, fields.month);
      parts.push(["month", text, ", "]);
    }
    if (fields.day) {
      const separator = monthIsNamed ? " " : fields.month ? "/" : ", ";
      parts.push(["day", number(read("Date"), fields.day), separator]);
    }
    if (fields.year) {
      const separator = !monthIsNamed ? "/" : fields.day ? ", " : " ";
      parts.push(["year", number(read("FullYear"), fields.year), fields.month || fields.day ? separator : ", "]);
    }
    return parts;
  };

  const HOURS = {
    h11: (hour, width) => number(hour % 12, width),
    h12: (hour, width) => number(hour % 12 || 12, width),
    h23: (hour) => twoDigits(hour),
    h24: (hour) => twoDigits(hour || 24),
  };

  // The zone as its distance from GMT, which is how a browser names a zone that English
  // has no abbreviation for.
  const zoneName = (width, utc, moment) => {
    const long = width.startsWith("long");
    if (utc) return long ? "Coordinated Universal Time" : "UTC";
    const minutes = -moment.getTimezoneOffset();
    if (minutes === 0) return "GMT";
    const hours = Math.floor(Math.abs(minutes) / 60);
    const rest = Math.abs(minutes) % 60;
    const short = rest ? `${hours}:${twoDigits(rest)}` : `${hours}`;
    return `GMT${minutes < 0 ? "-" : "+"}${long ? `${twoDigits(hours)}:${twoDigits(rest)}` : short}`;
  };

  const timeParts = ({ fields, hourCycle, utc }, read, moment) => {
    const parts = [];
    const twelve = hourCycle === "h11" || hourCycle === "h12";
    if (fields.hour) parts.push(["hour", HOURS[hourCycle](read("Hours"), fields.hour), ""]);
    const alone = !fields.hour && !(fields.minute && fields.second);
    for (const [name, getter] of [["minute", "Minutes"], ["second", "Seconds"]]) {
      if (fields[name]) parts.push([name, alone ? String(read(getter)) : twoDigits(read(getter)), ":"]);
    }
    if (fields.hour && twelve) parts.push(["dayPeriod", read("Hours") < 12 ? "AM" : "PM", " "]);
    if (fields.timeZoneName) parts.push(["timeZoneName", zoneName(fields.timeZoneName, utc, moment), " "]);
    return parts;
  };

  const partsOf = (resolved, value) => {
    const { fields, utc } = resolved;
    const moment = new Date(value === undefined ? Date.now() : Number(value));
    if (Number.isNaN(moment.getTime())) throw new RangeError("Invalid time value");
    const read = (name) => moment[`get${utc ? "UTC" : ""}${name}`]();
    const date = dateParts(fields, read);
    const time = timeParts(resolved, read, moment);
    const onlyWeekday = date.length === 1 && date[0][0] === "weekday";
    if (date.length > 0 && time.length > 0) time[0][2] = onlyWeekday ? " " : fields.month === "long" ? " at " : ", ";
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
      const { fields, styles, hourCycle, timeZone } = this.#resolved;
      const hours = fields.hour ? { hourCycle, hour12: hourCycle === "h11" || hourCycle === "h12" } : {};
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
  DateTimeFormat.prototype.constructor = callable;

  // QuickJS writes these in a form of its own that follows neither the options nor the
  // device's hour cycle.
  const localized = (name, required, defaults) => {
    const method = function (locales, options = {}) {
      const asked = Object(options);
      const chosen = [...required, "dateStyle", "timeStyle"].some((field) => asked[field] !== undefined);
      return new DateTimeFormat(locales, chosen ? asked : { ...asked, ...defaults }).format(this);
    };
    Object.defineProperty(Date.prototype, name, { value: method, writable: true, configurable: true });
  };
  localized("toLocaleString", [...DATE_FIELDS, ...TIME_FIELDS], { ...DATE, ...SECONDS });
  localized("toLocaleDateString", DATE_FIELDS, DATE);
  localized("toLocaleTimeString", TIME_FIELDS, SECONDS);
  const intl = { DateTimeFormat: callable, [Symbol.toStringTag]: "Intl" };
  Object.defineProperty(globalThis, "Intl", { value: intl, writable: true, configurable: true });
})();
