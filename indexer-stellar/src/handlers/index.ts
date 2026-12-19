// Handler entry point, imported by main.ts and by test/setup.ts. Each module registers its handlers
// with indexer.onEvent (from "envio", the shim) when imported.
import "./CreatorRegistry.js";
import "./Character.js";
import "./SplitVault.js";
import "./Jury.js";
import "./QuestEscrow.js";
import "./PredictionBattle.js";
import "./CommunityTreasury.js";
import "./ClipBoard.js";
