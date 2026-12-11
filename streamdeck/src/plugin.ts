import streamDeck from "@elgato/streamdeck";

import { app } from "./app";
import { registerDial } from "./dial";
import { registerKeys } from "./keys";

registerKeys();
registerDial();
app.connect();
void streamDeck.connect();
