// The funding battery's product cases, against the CLI signing host.
//
// The host offers `fundtest-provider` from dotNS and runs
// `scripts/funding-worker.ts` as its worker, started when the core asks for
// it. The product and the worker are separate processes: the worker picks
// what to do from each session's direction and amount, and records what it
// did in a journal. Each case reads that journal and the host's transcript,
// so a pass never rests on the product's word alone.
//
// The run spans a host restart: `runFundingStart` leaves one inbound session
// at its top-up, and `runFundingResume`, in a new host process on the same
// storage, checks the core restarts the worker for it and delivers it.
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import type {
  ObservableLike,
  TrUApiClient,
} from "../../../../js/packages/truapi/src/index.ts";
import type {
  FundingUpdate,
  HostFundingStatusSubscribeItem,
} from "../../../../js/packages/truapi/src/generated/types.ts";
import type { DiagnosisRow } from "./diagnosis.ts";

/** What each session's direction and amount ask the worker to do. */
export const AMOUNTS = {
  /** Show a screen, top up `DELIVERED_CREDIT` and deliver. */
  delivered: 1_000n,
  /** Request a payment, then report the payout once released. */
  released: 500n,
  /** Answer the user's cancel with Stopped. */
  cancelled: 300n,
  /** Take the payment, then answer the cancel with an offer. */
  offered: 250n,
  /** Top up and stop there, to finish after the host restarts. */
  resumed: 1_100n,
} as const;
export const DELIVERED_CREDIT = 900n;
export const CANCEL_FEE = 3n;

export const WAIT_MS = 15_000;

export type HexString = `0x${string}`;

export const randomId = (): HexString =>
  `0x${crypto.getRandomValues(new Uint8Array(32)).toHex()}`;

export const stringify = (value: unknown) =>
  JSON.stringify(value, (_, inner) =>
    typeof inner === "bigint" ? inner.toString() : inner,
  );

/** The JSON lines a file holds. A line still being written is skipped. */
export function jsonLines<Line>(path: string): Line[] {
  if (!existsSync(path)) return [];
  return readFileSync(path, "utf8")
    .split("\n")
    .filter((line) => line.length > 0)
    .flatMap((line) => {
      try {
        return [JSON.parse(line) as Line];
      } catch {
        return [];
      }
    });
}

/** Wait until `reached` answers something, up to `WAIT_MS`. */
export async function until<T>(
  reached: () => T | undefined,
  what: string,
): Promise<T> {
  const deadline = Date.now() + WAIT_MS;
  for (;;) {
    const hit = reached();
    if (hit !== undefined) return hit;
    if (Date.now() >= deadline) throw new Error(`never saw ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
}

/** One line of the host's transcript. */
export interface HostLine {
  kind: string;
  intent?: string;
  provider?: string | null;
  product?: string | null;
  contact?: string;
  tag?: string;
  amount?: string | null;
  progress?: string | null;
  outcome?: string;
  link?: string;
  answer?: string;
  transition?: string;
  providers?: string[];
  quotes?: { provider: string; state: string }[];
}

/** Wait for the host's transcript at `path` to hold a matching line. */
export const hostSaw = (
  path: string,
  match: (line: HostLine) => boolean,
  what: string,
) =>
  until(() => jsonLines<HostLine>(path).find(match), `the host record ${what}`);

/** One line of the worker's journal. `pid` names the worker process. */
export interface WorkerLine {
  pid: number;
  kind: "quoted" | "assigned" | "cancel" | "settled" | "step";
  intent?: string;
  quoteId?: string;
  lastUpdate?: FundingUpdate;
  decision?: string;
  step?: string;
  ok?: boolean;
  output?: string;
  topUpId?: string;
}

/** Wait for the worker's `kind` record about session `intent`. */
export const workerDid = (
  path: string,
  kind: WorkerLine["kind"],
  intent: string,
  step?: string,
) =>
  until(
    () =>
      jsonLines<WorkerLine>(path).find(
        (line) =>
          line.kind === kind &&
          line.intent === intent &&
          (step === undefined || line.step === step),
      ),
    `the worker's ${step ?? kind} on ${intent}`,
  );

/** Wait for the worker's step `step` on `intent`, failing if it failed. */
async function stepDone(path: string, intent: string, step: string) {
  const done = await workerDid(path, "step", intent, step);
  if (!done.ok) throw new Error(`the worker's ${step} failed: ${done.output}`);
  return done;
}

/** Every item a stream emits until it completes. */
function untilComplete<Item>(
  stream: ObservableLike<Item>,
  what: string,
): Promise<Item[]> {
  return new Promise<Item[]>((resolve, reject) => {
    const items: Item[] = [];
    const timer = setTimeout(() => {
      subscription.unsubscribe();
      reject(new Error(`timed out waiting for ${what} to end`));
    }, WAIT_MS);
    const subscription = stream.subscribe({
      next: (item) => items.push(item),
      error(reason: unknown) {
        clearTimeout(timer);
        reject(new Error(`${what} failed: ${stringify(reason)}`));
      },
      complete() {
        clearTimeout(timer);
        resolve(items);
      },
    });
  });
}

/** Type a command into the host, as the user at its terminal would. The
 *  battery hands the host the pipe `TRUAPI_FUNDING_USER` as its stdin. */
function actAsUser(command: string) {
  const pipe = process.env.TRUAPI_FUNDING_USER;
  if (!pipe) throw new Error("TRUAPI_FUNDING_USER not set");
  appendFileSync(pipe, `${command}\n`);
}

/** An amount in CASH units as the user types it. */
const typed = (units: bigint) =>
  `${units / 1_000_000n}.${(units % 1_000_000n).toString().padStart(6, "0")}`;

async function requestFunding(
  client: TrUApiClient,
  direction: "In" | "Out",
  amount: bigint,
): Promise<string> {
  const requested = await client.funding.request({ direction, amount });
  if (requested.isErr()) {
    throw new Error(`funding.request failed: ${stringify(requested.error)}`);
  }
  return requested.value.intent;
}

/** The session's last status, once it ends. */
async function ended(
  client: TrUApiClient,
  intent: string,
): Promise<HostFundingStatusSubscribeItem | undefined> {
  const items = await untilComplete(
    client.funding.statusSubscribe({ request: { intent } }),
    `session ${intent}`,
  );
  return items.at(-1);
}

/** A case runner: one row per case, passing on a returned output and
 *  failing on a thrown error, so one stuck case does not stop the rest. */
function cases(rows: DiagnosisRow[]) {
  return async (methodName: string, check: () => Promise<string>) => {
    const startedAt = performance.now();
    const push = (status: DiagnosisRow["status"], output: string) =>
      rows.push({
        id: `Funding/${methodName}`,
        serviceName: "Funding",
        methodName,
        status,
        output,
        durationMs: Math.round(performance.now() - startedAt),
      });
    try {
      push("pass", await check());
    } catch (error) {
      push("fail", error instanceof Error ? error.message : String(error));
    }
  };
}

/** The files the cases read, and the provider the battery offers. */
export interface FundingRun {
  hostLog: string;
  workerLog: string;
  provider: string;
}

/** What the first run leaves for the run after the restart. */
export interface ResumedSession {
  intent: string;
  topUpId: string;
}

/** The host's starts and stops of the provider's worker, each with its
 *  position in the transcript. */
const workerTransitions = ({ hostLog, provider }: FundingRun) =>
  jsonLines<HostLine>(hostLog).flatMap((line, index) =>
    line.kind === "worker" && line.provider === provider && line.transition
      ? [{ index, transition: line.transition }]
      : [],
  );

/** The cases before the restart. */
export async function runFundingStart(
  client: TrUApiClient,
  run: FundingRun,
): Promise<{ rows: DiagnosisRow[]; resumed?: ResumedSession }> {
  const { hostLog, workerLog } = run;
  const rows: DiagnosisRow[] = [];
  const check = cases(rows);

  // The provider's App opens under its dotNS label on the stack's web gateway.
  const providerLabel = run.provider.split(".")[0];

  // Nothing has asked for the worker yet, so the host runs none.
  const runningBefore = workerTransitions(run).length > 0;
  let delivered = "";

  await check("request_in_delivered", async () => {
    delivered = await requestFunding(client, "In", AMOUNTS.delivered);
    const assigned = await workerDid(workerLog, "assigned", delivered);
    await hostSaw(
      hostLog,
      (line) =>
        line.kind === "presented" &&
        line.intent === delivered &&
        (line.quotes ?? []).some(
          (quote) => quote.state === `Quoted:${assigned.quoteId}`,
        ),
      `of the worker's quote for ${delivered}`,
    );
    await hostSaw(
      hostLog,
      (line) =>
        line.kind === "frame" &&
        line.intent === delivered &&
        line.link?.startsWith(`https://${providerLabel}.`) === true &&
        line.link.endsWith("/kyc"),
      `of the link to the provider's screen`,
    );
    const last = await ended(client, delivered);
    if (last?.tag !== "Delivered" || last.value.credited !== DELIVERED_CREDIT) {
      throw new Error(`ended as ${stringify(last)}`);
    }
    return "the overlay listed the worker's quote, the user picked it, the screen printed as a link, and the top-up delivered the session";
  });

  await check("worker_started_on_demand", async () => {
    if (runningBefore) {
      throw new Error("the worker was running before anything asked for it");
    }
    if (
      !workerTransitions(run).some(({ transition }) => transition === "Start")
    ) {
      throw new Error("the host never started the worker");
    }
    return "the host started the worker only once the overlay needed a quote";
  });

  await check("worker_restarted_after_stop", async () => {
    const stopped = await until(
      () =>
        workerTransitions(run).findLast(
          ({ transition }) => transition === "Stop",
        ),
      "the host stopping the worker",
    );
    const first = await workerDid(workerLog, "assigned", delivered);
    const intent = await requestFunding(client, "In", AMOUNTS.delivered);
    const assigned = await workerDid(workerLog, "assigned", intent);
    const restarted = workerTransitions(run).some(
      ({ index, transition }) =>
        transition === "Start" && index > stopped.index,
    );
    if (!restarted || assigned.pid === first.pid) {
      throw new Error(
        `restarted=${restarted}, pids ${first.pid} and ${assigned.pid}`,
      );
    }
    const last = await ended(client, intent);
    if (last?.tag !== "Delivered")
      throw new Error(`ended as ${stringify(last)}`);
    return "the host stopped the worker once its sessions ended and started a new process for the next one";
  });

  await check("request_out_released", async () => {
    const intent = await requestFunding(client, "Out", AMOUNTS.released);
    const last = await ended(client, intent);
    if (last?.tag !== "Released" || last.value.debited !== AMOUNTS.released) {
      throw new Error(`ended as ${stringify(last)}`);
    }
    await stepDone(workerLog, intent, "payout");
    // The core holds the worker until the payout is reported, then stops it.
    const released = jsonLines<HostLine>(hostLog).findIndex(
      (line) => line.intent === intent && line.tag === "Released",
    );
    await until(
      () =>
        workerTransitions(run).find(
          ({ index, transition }) => transition === "Stop" && index > released,
        ),
      "the host stopping the worker after the payout",
    );
    return "the payment completed on the ledger, the core released the session, and kept the worker until it reported the payout";
  });

  await check("provider_cancel", async () => {
    const intent = await requestFunding(client, "In", AMOUNTS.cancelled);
    await workerDid(workerLog, "assigned", intent);
    actAsUser(`/funds cancel ${intent}`);
    await workerDid(workerLog, "cancel", intent);
    const last = await ended(client, intent);
    if (last?.tag !== "Failed" || last.value.reason.tag !== "Cancelled") {
      throw new Error(`ended as ${stringify(last)}`);
    }
    return "the user's cancel reached the worker, which stopped, and the session ended cancelled";
  });

  await check("provider_cancel_offer_accepted", async () => {
    const intent = await requestFunding(client, "In", AMOUNTS.offered);
    await stepDone(workerLog, intent, "payment_received");
    actAsUser(`/funds cancel ${intent}`);
    await hostSaw(
      hostLog,
      (line) =>
        line.kind === "cancel-confirm" &&
        line.intent === intent &&
        line.answer === "Accepted",
      `of the user accepting the offer on ${intent}`,
    );
    const settled = await workerDid(workerLog, "settled", intent);
    if (settled.decision !== "Accepted") {
      throw new Error(`the worker heard ${stringify(settled)}`);
    }
    const last = await ended(client, intent);
    if (last?.tag !== "Failed" || last.value.reason.tag !== "Refunded") {
      throw new Error(`ended as ${stringify(last)}`);
    }
    return "after the payment arrived the worker offered terms, the user accepted, and the worker refunded";
  });

  await check("user_adds_funds", async () => {
    actAsUser(`/funds add crypto ${typed(AMOUNTS.cancelled)} polkadot:USDT`);
    const { intent } = await hostSaw(
      hostLog,
      (line) =>
        line.kind === "presented" &&
        line.product === null &&
        line.outcome === "Started",
      "of the user's own session starting",
    );
    if (!intent) throw new Error("the host named no session");
    await workerDid(workerLog, "assigned", intent);
    actAsUser(`/funds resume ${intent}`);
    await hostSaw(
      hostLog,
      (line) => line.kind === "resumed" && line.intent === intent,
      `of the user resuming ${intent}`,
    );
    actAsUser(`/funds cancel ${intent}`);
    await workerDid(workerLog, "cancel", intent);
    await hostSaw(
      hostLog,
      (line) => line.kind === "cancel" && line.intent === intent,
      `of the user's cancel of ${intent}`,
    );
    return "the user's /funds add opened a session with no product behind it, the worker took it, and the user resumed and cancelled it";
  });

  await check("user_pays_contact", async () => {
    const amount = 500_000n;
    actAsUser(`/funds send contact alice ${typed(amount)}`);
    const paid = await hostSaw(
      hostLog,
      (line) => line.kind === "contact_payment" && line.contact === "alice",
      "of the payment to alice",
    );
    if (paid.amount !== amount.toString()) {
      throw new Error(`paid ${stringify(paid)}`);
    }
    return "the user's payment to a contact completed on the ledger";
  });

  // Left open for the run after the restart.
  let resumed: ResumedSession | undefined;
  await check("provider_tops_up", async () => {
    const intent = await requestFunding(client, "In", AMOUNTS.resumed);
    const { topUpId } = await stepDone(workerLog, intent, "top_up");
    if (!topUpId) throw new Error("the worker named no top-up");
    resumed = { intent, topUpId };
    return "the worker started a top-up, kept its id in its own storage, and named it in a Crediting report";
  });

  return { rows, resumed };
}

/** The case after the restart: the core starts the worker again for the
 *  session still open, and it finishes it from the state it kept. */
export async function runFundingResume(
  client: TrUApiClient,
  { hostLog, workerLog }: FundingRun,
  resumed: ResumedSession | undefined,
): Promise<DiagnosisRow[]> {
  const rows: DiagnosisRow[] = [];
  await cases(rows)("provider_resumes_after_restart", async () => {
    if (!resumed) throw new Error("the first run left no session open");
    const { intent, topUpId } = resumed;
    actAsUser(`/funds resume ${intent}`);
    await hostSaw(
      hostLog,
      (line) => line.kind === "resumed" && line.intent === intent,
      `of the user resuming ${intent}`,
    );
    const assigned = await until(
      () =>
        jsonLines<WorkerLine>(workerLog).findLast(
          (line) =>
            line.kind === "assigned" &&
            line.intent === intent &&
            line.lastUpdate !== undefined,
        ),
      `${intent} assigned again`,
    );
    const update = assigned.lastUpdate;
    if (
      update?.tag !== "In" ||
      update.value.tag !== "Crediting" ||
      update.value.value.topUpId !== topUpId
    ) {
      throw new Error(`assigned again with ${stringify(update)}`);
    }
    await stepDone(workerLog, intent, "kept_state");
    const last = await ended(client, intent);
    if (last?.tag !== "Delivered" || last.value.credited !== AMOUNTS.resumed) {
      throw new Error(`ended as ${stringify(last)}`);
    }
    await hostSaw(
      hostLog,
      (line) =>
        line.kind === "status" &&
        line.intent === intent &&
        line.tag === "Delivered",
      `of ${intent} delivered`,
    );
    return "the restarted host answered the user's /funds resume and started the worker for the open session, which resumed from its kept top-up and delivered";
  });
  return rows;
}
