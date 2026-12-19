import { handlePasskeyPost } from "@/lib/server/profile-routes";
import { profileDeps } from "@/lib/server/runtime";

// Files the passkey that signs for a smart account (trust on first use). See lib/server/passkeys.ts.
export const runtime = "nodejs";
export const dynamic = "force-dynamic";

export async function POST(request: Request) {
  return handlePasskeyPost(request, profileDeps(request));
}
