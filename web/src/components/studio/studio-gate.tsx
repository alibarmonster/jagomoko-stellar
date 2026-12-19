"use client";

import * as React from "react";
import Link from "next/link";
import { routes } from "@/lib/routing/routes";
import { useSession } from "@/components/session";
import { Button, ButtonLink } from "@/components/ui/button";
import { Wordmark } from "@/components/ui/sigil";
import { SignInForm } from "@/components/app/sign-in-form";
import { useSignOut } from "@/hooks/use-sign-out";
import { OpenRealm } from "./open-realm";

function GateFrame({ children }: { children: React.ReactNode }) {
  const s = useSession();
  const signOut = useSignOut();
  return (
    <div className="min-h-dvh bg-canvas">
      <header className="border-b border-line">
        <div className="container-page flex h-14 items-center justify-between">
          <Link href={routes.home} className="rounded-sm" aria-label="jagomoko home">
            <Wordmark />
          </Link>
          {s.signedIn ? (
            <Button variant="ghost" size="sm" onClick={() => void signOut()}>
              Sign out
            </Button>
          ) : null}
        </div>
      </header>
      <main id="main" className="mx-auto max-w-xl px-4 py-10 md:py-16">
        {children}
      </main>
    </div>
  );
}

/**
 * The creator studio is for streamers who have opened a realm. In chain mode it checks, in order:
 * signed in? has a realm? Only then does the studio itself show. (Sample mode is always open.)
 */
export function StudioGate({ children }: { children: React.ReactNode }) {
  const s = useSession();
  if (s.mode === "sample") return <>{children}</>;

  if (!s.ready) {
    return (
      <GateFrame>
        <div className="h-64 animate-pulse-soft rounded-md bg-sunken" aria-busy="true" />
      </GateFrame>
    );
  }

  if (!s.signedIn) {
    return (
      <GateFrame>
        <p className="font-mono text-2xs text-subtle">Creator studio</p>
        <h1 className="sr-only">Sign in to the creator studio</h1>
        <div className="mt-3 rounded-lg border border-line bg-surface p-5 shadow-sm md:p-6">
          <SignInForm
            title="Start your guild"
            subtitle="Sign in with your passkey to start your guild and your first quest. No app, no wallet. Just a passkey."
          />
        </div>
        <p className="mt-4 text-xs text-muted">
          Here to watch and play instead? <Link href={routes.home} className="underline decoration-line-strong underline-offset-2 hover:text-ink">Back to the front page</Link>.
        </p>
      </GateFrame>
    );
  }

  if (!s.state.realm) {
    return (
      <GateFrame>
        <OpenRealm />
        {/* signing in lands here; someone who came to watch and play can skip the guild for now */}
        <ButtonLink href={routes.realms} variant="ghost" size="lg" className="mt-2 w-full">
          Not now
        </ButtonLink>
        <p className="mt-1 text-center text-xs text-muted">Browse the guilds and play instead. You can start yours any time from your account menu.</p>
      </GateFrame>
    );
  }

  return <>{children}</>;
}
