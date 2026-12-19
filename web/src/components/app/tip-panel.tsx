"use client";

import * as React from "react";
import { formatUsd, usd, type Usd } from "@/lib/utils/money";
import { formatXlm, parseXlm } from "@/lib/utils/xlm";
import { xlmTipCheck } from "@/lib/tips/xlm-quote";
import { tipAmountText } from "@/lib/data/activity-display";
import type { Split } from "@/lib/domain/outcomes";
import { cleanText, LIMITS } from "@/lib/utils/sanitize";
import { sleep } from "@/lib/utils/sleep";
import { xpForTip } from "@/lib/domain/xp";
import { viewTx } from "@/lib/chain/explorer";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { AmountPicker } from "@/components/ui/amount-picker";
import { Field, FieldError, Input } from "@/components/ui/field";
import { SplitBar } from "@/components/ui/progress";
import { SlideToConfirm } from "@/components/ui/slide-to-confirm";
import { Switch } from "@/components/ui/switch";
import { SquishSwitch } from "@/components/ui/squish-switch";
import { useToast } from "@/components/ui/toast";
import { useSession } from "@/components/session";
import { useWeb3 } from "@/components/experience";
import { useEffectiveSplit } from "@/components/studio/studio-store";
import { useXlmQuote } from "@/hooks/use-xlm-quote";
import { AuthDialog } from "./auth-dialog";
import { useCelebrate } from "./reward";

/** Digits and a single dot, at most 7 decimals (a stroop): what the XLM amount field accepts. */
function xlmInput(raw: string): string {
  let t = raw.replace(/[^\d.]/g, "");
  const dot = t.indexOf(".");
  if (dot !== -1) t = t.slice(0, dot + 1) + t.slice(dot + 1).replace(/\./g, "").slice(0, 7);
  return t.slice(0, 20);
}

/**
 * Tip the creator, in USDC (practice gold) or XLM. The split is shown for the exact amount before you
 * press the button; an XLM amount is priced first ("≈ $x.xx") and must be worth $1 to $100.
 */
export function TipPanel({
  creatorId,
  creatorName,
  split: splitProp,
  className,
}: {
  /** the realm's on-chain id */
  creatorId: string;
  creatorName: string;
  /** the real split of the realm (live data); the sample studio's split is used when omitted */
  split?: Split;
  className?: string;
}) {
  const studioSplit = useEffectiveSplit();
  const split = splitProp ?? studioSplit;
  const uid = React.useId(); // both the mobile and desktop panel are in the DOM, so ids must be unique
  const session = useSession();
  const web3 = useWeb3();
  const celebrate = useCelebrate();
  const { push } = useToast();
  const [asset, setAsset] = React.useState<"usdc" | "xlm">("usdc");
  const [amount, setAmount] = React.useState<Usd | null>(usd(5));
  const [xlmText, setXlmText] = React.useState("10");
  const [memo, setMemo] = React.useState("");
  const [anonymous, setAnonymous] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);

  const xlm = asset === "xlm";
  const stroops = xlm ? parseXlm(xlmText) : null;
  const quote = useXlmQuote(stroops, session.mode === "sample");
  // only a quote for the amount in the field counts (the field may have just changed)
  const xlmCheck = xlmTipCheck(quote, stroops);
  const fresh = quote.status === "ok" && quote.stroops === stroops ? quote : null;

  const ready = session.signedIn && session.hasCharacter;
  const short = !xlm && amount !== null && session.state.balance < amount;
  const cleaned = cleanText(memo, LIMITS.memo);
  // what the tip is worth in dollars: the split, the XP and the vault's bounds all go by it
  const worth: Usd | null = xlm ? (fresh?.usd ?? null) : amount;
  // "12.5 XLM" on the button, "12.5 XLM (≈ $1.50)" once sent
  const xlmLabel = stroops !== null ? `${formatXlm(stroops)} XLM` : "";

  /** The slider's confirm: true when the tip went through. */
  async function send(): Promise<boolean> {
    if (xlm ? stroops === null || !xlmCheck.ok : amount === null) return false;
    setError(null);
    if (session.mode === "sample") await sleep(600);
    const r =
      xlm && stroops !== null && xlmCheck.ok
        ? await session.actions.tipXlm(creatorId, { stroops, usd: xlmCheck.usd }, memo, { anonymous })
        : await session.actions.tip(creatorId, amount!, memo, { anonymous });
    if (!r.ok) {
      setError(r.error);
      return false;
    }
    setMemo("");
    const sent = xlm && stroops !== null && xlmCheck.ok ? tipAmountText({ amount: xlmCheck.usd, xlm: stroops }) : formatUsd(amount!);
    push({
      tone: "success",
      title: `Sent ${sent} to ${creatorName}${anonymous ? " anonymously" : ""}`,
      description: "Your tip was split between the creator and the community.",
      action: viewTx(r.tx),
    });
    if (session.state.character) celebrate(r.value, session.state.character.role);
    return true;
  }

  return (
    <Card className={className}>
      <div className="p-4 md:p-5">
        <h2 className="text-lg text-ink">Tip {creatorName}</h2>
        <p className="mt-0.5 text-sm text-muted">Every tip splits instantly, and the split is public.</p>

        <div className="mt-4 flex items-center justify-between gap-3">
          <span className="text-sm font-medium text-ink">Tip in</span>
          <SquishSwitch
            checked={xlm}
            onCheckedChange={(on) => setAsset(on ? "xlm" : "usdc")}
            label="Tip in XLM instead of USDC"
            offLabel="USDC"
            onLabel="XLM"
            offHint="Practice gold (mock USDC)"
            onHint="Native XLM, priced in dollars by the Reflector oracle"
          />
        </div>

        {xlm ? (
          <div className="mt-4">
            <label htmlFor={`${uid}-xlm`} className="mb-1.5 block text-sm font-medium text-ink">
              Amount
            </label>
            <Input
              id={`${uid}-xlm`}
              suffixText="XLM"
              inputMode="decimal"
              autoComplete="off"
              placeholder="0"
              value={xlmText}
              onChange={(e) => setXlmText(xlmInput(e.target.value))}
              invalid={quote.status === "error" || (fresh !== null && !xlmCheck.ok)}
              aria-describedby={`${uid}-xlm-quote`}
              className="max-w-[12rem]"
            />
            <p id={`${uid}-xlm-quote`} className="mt-1.5 font-mono text-xs text-subtle tnum" aria-live="polite">
              {fresh
                ? `≈ ${formatUsd(fresh.usd, { cents: "always" })}${xlmCheck.ok ? "" : ` · ${xlmCheck.reason}`}`
                : stroops === null
                  ? "Worth $1 to $100 per tip."
                  : xlmCheck.ok
                    ? null
                    : xlmCheck.reason}
            </p>
          </div>
        ) : (
          <AmountPicker value={amount} onChange={setAmount} id={`${uid}-amount`} className="mt-4" />
        )}

        <Field
          label="Say something (optional)"
          htmlFor={`${uid}-memo`}
          counter={`${Array.from(cleaned.value).length}/${LIMITS.memo}`}
          className="mt-4"
        >
          <Input
            id={`${uid}-memo`}
            value={memo}
            maxLength={200}
            placeholder="gg, that clutch was unreal"
            onChange={(e) => setMemo(e.target.value)}
          />
        </Field>

        <label htmlFor={`${uid}-anon`} className="mt-4 flex cursor-pointer items-start gap-3 text-sm text-ink">
          <Switch id={`${uid}-anon`} checked={anonymous} onCheckedChange={setAnonymous} className="mt-0.5" />
          <span>
            Hide my name
            <span className="mt-0.5 block text-xs text-muted">
              {anonymous
                ? web3
                  ? "You’ll show as Anonymous on stream and in the guild. The blockchain only shows your account address, never your name."
                  : "You’ll show as Anonymous on stream and in the guild."
                : `${creatorName} and the stream will see your name.`}
            </span>
          </span>
        </label>

        {worth !== null ? (
          <div className="mt-4 rounded-md bg-sunken p-3">
            <p className="mb-2 text-xs text-subtle">
              Your {xlm ? `${xlmLabel} (≈ ${formatUsd(worth, { cents: "always" })})` : formatUsd(worth, { cents: "always" })} goes to
            </p>
            <SplitBar split={split} amount={worth} />
            {session.state.character ? (
              <p className="mt-2.5 font-mono text-2xs text-subtle">
                You earn <span className="text-signal-ink tnum">+{xpForTip(worth).toString()} XP</span>
              </p>
            ) : null}
          </div>
        ) : null}

        {error ? <FieldError className="mt-3">{error}</FieldError> : null}

        <div className="mt-4">
          {!session.ready ? (
            <div className="h-12" aria-hidden />
          ) : ready ? (
            xlm ? (
              <SlideToConfirm
                label={xlmCheck.ok ? `Slide to tip ${xlmLabel}` : xlmCheck.reason}
                doneLabel={`Sent ${xlmLabel}`}
                disabled={!xlmCheck.ok || stroops === null}
                onConfirm={send}
              />
            ) : (
              <SlideToConfirm
                label={amount === null ? "Pick an amount" : short ? "Not enough practice gold" : `Slide to tip ${formatUsd(amount)}`}
                doneLabel={`Sent ${formatUsd(amount ?? 0n)}`}
                disabled={amount === null || short}
                onConfirm={send}
              />
            )
          ) : (
            <AuthDialog
              trigger={
                <Button size="lg" className="w-full">
                  Create your character to tip
                </Button>
              }
            />
          )}
        </div>

      </div>
    </Card>
  );
}
