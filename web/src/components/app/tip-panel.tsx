"use client";

import * as React from "react";
import { formatUsd, usd, type Usd } from "@/lib/utils/money";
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
import { useToast } from "@/components/ui/toast";
import { useSession } from "@/components/session";
import { useWeb3 } from "@/components/experience";
import { useEffectiveSplit } from "@/components/studio/studio-store";
import { AuthDialog } from "./auth-dialog";
import { useCelebrate } from "./reward";

/** Tip the creator. The split is shown for the exact amount before you press the button. */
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
  const [amount, setAmount] = React.useState<Usd | null>(usd(5));
  const [memo, setMemo] = React.useState("");
  const [anonymous, setAnonymous] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);

  const ready = session.signedIn && session.hasCharacter;
  const short = amount !== null && session.state.balance < amount;
  const cleaned = cleanText(memo, LIMITS.memo);

  /** The slider's confirm: true when the tip went through. */
  async function send(): Promise<boolean> {
    if (amount === null) return false;
    setError(null);
    if (session.mode === "sample") await sleep(600);
    const r = await session.actions.tip(creatorId, amount, memo, { anonymous });
    if (!r.ok) {
      setError(r.error);
      return false;
    }
    setMemo("");
    push({
      tone: "success",
      title: `Sent ${formatUsd(amount)} to ${creatorName}${anonymous ? " anonymously" : ""}`,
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

        <AmountPicker value={amount} onChange={setAmount} id={`${uid}-amount`} className="mt-4" />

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

        {amount !== null ? (
          <div className="mt-4 rounded-md bg-sunken p-3">
            <p className="mb-2 text-xs text-subtle">Your {formatUsd(amount, { cents: "always" })} goes to</p>
            <SplitBar split={split} amount={amount} />
            {session.state.character ? (
              <p className="mt-2.5 font-mono text-2xs text-subtle">
                You earn <span className="text-signal-ink tnum">+{xpForTip(amount).toString()} XP</span>
              </p>
            ) : null}
          </div>
        ) : null}

        {error ? <FieldError className="mt-3">{error}</FieldError> : null}

        <div className="mt-4">
          {!session.ready ? (
            <div className="h-12" aria-hidden />
          ) : ready ? (
            <SlideToConfirm
              label={amount === null ? "Pick an amount" : short ? "Not enough practice gold" : `Slide to tip ${formatUsd(amount)}`}
              doneLabel={`Sent ${formatUsd(amount ?? 0n)}`}
              disabled={amount === null || short}
              onConfirm={send}
            />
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
