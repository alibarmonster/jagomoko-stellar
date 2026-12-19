// Loaded before every test file (vitest setupFiles): registers every handler, as Envio did from its
// config, and gives the handlers the deployed contract ids on chain 0 (Jury tells quest cases from
// battle cases by the client address).
import "../src/handlers/index.js";
import { indexer } from "envio";
import { chainConfig, loadDeployment } from "../src/deployment.js";

indexer.chains[0] = chainConfig(loadDeployment());
