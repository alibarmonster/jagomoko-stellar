"use client";

import type { Split } from "@/lib/domain/outcomes";
import { Mascot } from "@/components/ui/mascot";
import { TipPanel } from "./tip-panel";

/** Where the QR on stream leads: the everyday tip, from a phone or a laptop. */
export function TipPage({ creatorId, creatorName, split }: { creatorId: string; creatorName: string; split: Split }) {
  return (
    /* Moko stands on the card's top edge */
    <div className="relative pt-12">
      <Mascot name="moko-hello" height={72} eager className="absolute right-6 top-0 z-10" />
      <TipPanel creatorId={creatorId} creatorName={creatorName} split={split} />
    </div>
  );
}
