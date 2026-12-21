/// <reference path="../runner.ts" />
// The funding battery's provider worker, run by the signing host in place of
// fundtest-provider's published one (`TRUAPI_FUNDING_WORKERS`).
//
// It quotes every ask one to one, takes every session the core assigns, and
// does what the session's direction and amount ask for (see `AMOUNTS`). Each
// call and step goes to the journal `TRUAPI_FUNDING_WORKER_LOG`, which the
// product's cases read. Every handler is idempotent, as the core repeats what
// is pending when a worker connects.
import { appendFileSync } from "node:fs";
import { ok } from "neverthrow";
import type {
  FundingAssignment,
  FundingCancelAnswer,
  FundingUpdate,
} from "../../../../../js/packages/truapi/src/generated/types.ts";
import {
  AMOUNTS,
  CANCEL_FEE,
  DELIVERED_CREDIT,
  hostSaw,
  randomId,
  stringify,
} from "../funding-e2e.ts";

const journal = process.env.TRUAPI_FUNDING_WORKER_LOG;
const hostLog = process.env.TRUAPI_FUNDING_LOG;
if (!journal || !hostLog) {
  throw new Error(
    "the worker needs TRUAPI_FUNDING_WORKER_LOG and TRUAPI_FUNDING_LOG",
  );
}

const record = (line: Record<string, unknown>) =>
  appendFileSync(journal, `${stringify({ pid: process.pid, ...line })}\n`);

/** Run `work` as step `step` of `intent`, and record how it went. */
async function step(
  intent: string,
  name: string,
  work: () => Promise<string | { output: string; topUpId: string }>,
) {
  try {
    const done = await work();
    const output = typeof done === "string" ? { output: done } : done;
    record({ kind: "step", intent, step: name, ok: true, ...output });
  } catch (error) {
    const output = error instanceof Error ? error.message : String(error);
    record({ kind: "step", intent, step: name, ok: false, output });
  }
}

async function report(intent: string, update: FundingUpdate) {
  const reported = await truapi.fundingProvider.report({ intent, update });
  if (reported.isErr()) {
    throw new Error(`report ${update.tag}: ${stringify(reported.error)}`);
  }
}

async function topUp(intent: string, amount: bigint, id = randomId()) {
  const started = await truapi.payment.topUp({
    amount,
    source: {
      tag: "ProductAccount",
      value: { derivationIndex: { tag: "Index", value: 0 } },
    },
    id,
    funding: intent,
  });
  if (started.isErr()) throw new Error(`topUp: ${stringify(started.error)}`);
  return id;
}

async function payOut(intent: string, amount: bigint) {
  const paymentId = randomId();
  const paid = await truapi.payment.request({
    amount,
    destination: `0x${"22".repeat(32)}`,
    id: paymentId,
    funding: intent,
  });
  if (paid.isErr()) throw new Error(`payment: ${stringify(paid.error)}`);
  await report(intent, {
    tag: "Out",
    value: { tag: "Collecting", value: { paymentId, amount } },
  });
}

/** The storage key the worker keeps a session's top-up id under. */
const stateKey = (intent: string) => `funding:${intent}`;

/** Sessions already being served, so a repeated assign starts nothing. */
const served = new Set<string>();
/** Sessions whose payment arrived, whose cancel gets an offer. */
const paid = new Set<string>();

/** Do what the session's direction and amount ask for. */
async function serve(session: FundingAssignment) {
  const { intent, direction, amount, lastUpdate } = session;
  if (lastUpdate !== undefined) {
    // Assigned again after a restart: finish from the kept top-up.
    if (`${direction}:${amount}` === `In:${AMOUNTS.resumed}`) {
      await step(intent, "kept_state", async () => {
        const kept = await truapi.localStorage.read({ key: stateKey(intent) });
        if (
          lastUpdate.tag !== "In" ||
          lastUpdate.value.tag !== "Crediting" ||
          kept.isErr() ||
          kept.value.value !== lastUpdate.value.value.topUpId
        ) {
          throw new Error(
            `last update ${stringify(lastUpdate)}, kept ${stringify(kept)}`,
          );
        }
        return "the kept top-up matches the last update";
      });
      // The core stops the worker once the session ends, so this is the
      // last thing it does.
      await report(intent, { tag: "In", value: { tag: "Delivered" } });
    }
    return;
  }
  switch (`${direction}:${amount}`) {
    case `In:${AMOUNTS.delivered}`:
      return step(intent, "deliver", async () => {
        const framed = await truapi.fundingProvider.presentFrame({
          intent,
          target: { tag: "App", value: { route: "/kyc" } },
        });
        if (framed.isErr() || framed.value.outcome.tag !== "Closed") {
          throw new Error(`presentFrame: ${stringify(framed)}`);
        }
        const topUpId = await topUp(intent, DELIVERED_CREDIT);
        await report(intent, {
          tag: "In",
          value: {
            tag: "Crediting",
            value: { topUpId, amount: DELIVERED_CREDIT },
          },
        });
        await report(intent, { tag: "In", value: { tag: "Delivered" } });
        return "showed a screen, credited and delivered";
      });
    case `Out:${AMOUNTS.released}`:
      await step(intent, "release", async () => {
        await payOut(intent, AMOUNTS.released);
        return "paid out";
      });
      // A released withdrawal holds the worker until its payout is
      // reported. The core stops the worker once it is, so the step is
      // recorded first.
      await step(intent, "payout", async () => {
        await hostSaw(
          hostLog,
          (line) =>
            line.kind === "status" &&
            line.intent === intent &&
            line.tag === "Released",
          `of ${intent} released`,
        );
        return "saw the release, reporting the payout";
      });
      return report(intent, {
        tag: "Out",
        value: { tag: "Payout", value: { outcome: { tag: "PaidOut" } } },
      });
    case `In:${AMOUNTS.offered}`:
      return step(intent, "payment_received", async () => {
        await report(intent, {
          tag: "In",
          value: { tag: "PaymentReceived", value: { finalized: true } },
        });
        paid.add(intent);
        return "the payment arrived";
      });
    case `In:${AMOUNTS.resumed}`:
      return step(intent, "top_up", async () => {
        const topUpId = randomId();
        // Kept before the top-up, so a restart in between still knows it.
        const kept = await truapi.localStorage.write({
          key: stateKey(intent),
          value: topUpId,
        });
        if (kept.isErr())
          throw new Error(`keep state: ${stringify(kept.error)}`);
        await topUp(intent, AMOUNTS.resumed, topUpId);
        await report(intent, {
          tag: "In",
          value: {
            tag: "Crediting",
            value: { topUpId, amount: AMOUNTS.resumed },
          },
        });
        return { output: "started the top-up and named it", topUpId };
      });
  }
}

/** How the worker answers the cancel of session `intent`. */
function cancelAnswer(intent: string): FundingCancelAnswer {
  if (paid.has(intent)) {
    return {
      tag: "Offer",
      value: { fee: CANCEL_FEE, refund: AMOUNTS.offered - CANCEL_FEE },
    };
  }
  return { tag: "Stopped" };
}

truapi.fundingProvider.onQuote(({ ask }) => {
  const quoteId = `q-${crypto.randomUUID()}`;
  record({ kind: "quoted", quoteId });
  return ok({
    tag: "Quoted",
    value: {
      quote: {
        quoteId,
        sendAmount: ask.amount,
        receiveAmount: ask.amount,
        providerFee: 0n,
        networkFee: 0n,
        etaSecs: 60n,
        assetDecimals: 2,
      },
    },
  });
});

truapi.fundingProvider.onAssign(({ session }) => {
  record({
    kind: "assigned",
    intent: session.intent,
    quoteId: session.quote?.quoteId,
    lastUpdate: session.lastUpdate,
  });
  if (!served.has(session.intent)) {
    served.add(session.intent);
    // After the answer goes out, so the core holds it before the next call.
    setTimeout(() => serve(session), 0);
  }
  return ok(undefined);
});

truapi.fundingProvider.onCancel(({ intent }) => {
  record({ kind: "cancel", intent });
  return ok(cancelAnswer(intent));
});

truapi.fundingProvider.onSettleCancel(({ intent, decision }) => {
  record({ kind: "settled", intent, decision: decision.tag });
  if (decision.tag === "Accepted") {
    setTimeout(
      () =>
        step(intent, "refund", async () => {
          await report(intent, {
            tag: "Failed",
            value: { reason: { tag: "Refunded" } },
          });
          return "returned the payment less the fee";
        }),
      0,
    );
  }
  return ok(undefined);
});
