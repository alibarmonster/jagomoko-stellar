import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { getWorld } from "@/lib/data";
import { TipPage } from "@/components/app/tip-page";

export async function generateMetadata({ params }: { params: Promise<{ handle: string }> }): Promise<Metadata> {
  const { handle } = await params;
  return { title: `Tip ${handle}` };
}

/** Where the QR on stream leads: tip a creator from a phone or a laptop. See TipPage. */
export default async function TipRoute({ params }: { params: Promise<{ handle: string }> }) {
  const { handle } = await params;
  const world = await getWorld(handle);
  if (!world) notFound();
  const { creator } = world;

  return (
    <div className="mx-auto max-w-md">
      <TipPage
        creatorId={creator.id}
        creatorName={creator.handle}
        split={{ creatorBps: creator.creatorBps, treasuryBps: creator.treasuryBps, communityBps: creator.communityBps }}
      />
    </div>
  );
}
