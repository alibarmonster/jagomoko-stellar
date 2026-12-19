"use client";

import * as React from "react";
import { ArrowRight } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FieldError } from "@/components/ui/field";
import { useSession } from "@/components/session";
import { usePending } from "@/hooks/use-pending";

/**
 * The sign-in form both popups share: a passkey, nothing to type. "Create with passkey" makes a new
 * account (the device asks for a fingerprint, face or PIN); "Sign in with passkey" uses one made before.
 * `primary` picks which of the two leads. Starting an account moves the session on at once (the account
 * starts in the background), so this form can unmount before the attempt settles: its error lives in
 * the caller, which stays mounted.
 */
export function PasskeyForm({
  primary = "create",
  error,
  onError,
  onSignedIn,
}: {
  primary?: "create" | "signin";
  error: string | null;
  onError: (error: string | null) => void;
  /** right after the passkey is accepted (the account may still be starting) */
  onSignedIn?: () => void;
}) {
  const { actions, ready, mode } = useSession();
  const { pending, run } = usePending();
  const [busy, setBusy] = React.useState<"create" | "signin" | null>(null);

  const go = (which: "create" | "signin") =>
    run(async () => {
      onError(null);
      setBusy(which);
      try {
        const r = await (which === "create" ? actions.createAccount() : actions.signIn());
        if (!r.ok) onError(r.error);
        else onSignedIn?.();
      } finally {
        setBusy(null);
      }
    });

  const create = (
    <Button
      key="create"
      variant={primary === "create" ? "primary" : "secondary"}
      size="lg"
      className="w-full"
      loading={busy === "create" || (primary === "create" && !ready)}
      disabled={pending && busy !== "create"}
      onClick={() => void go("create")}
    >
      Create with passkey
      {primary === "create" ? <ArrowRight aria-hidden /> : null}
    </Button>
  );
  const signIn = (
    <Button
      key="signin"
      variant={primary === "signin" ? "primary" : "secondary"}
      size="lg"
      className="w-full"
      loading={busy === "signin" || (primary === "signin" && !ready)}
      disabled={pending && busy !== "signin"}
      onClick={() => void go("signin")}
    >
      Sign in with passkey
      {primary === "signin" ? <ArrowRight aria-hidden /> : null}
    </Button>
  );

  return (
    <div>
      <div className="flex flex-col gap-2.5">{primary === "create" ? [create, signIn] : [signIn, create]}</div>
      <FieldError>{error}</FieldError>
      {mode === "sample" ? <p className="mt-2 font-mono text-2xs text-subtle">Sample mode: no passkey needed.</p> : null}
    </div>
  );
}
