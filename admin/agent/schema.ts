/** An agent tool's input, as JSON Schema: an object of these properties, a string described. Apart from the bridge, so a screen's tools do not bring it. */
export const obj = (properties: Record<string, unknown> = {}, required: string[] = []) => ({ type: "object", properties, required });
export const str = (description: string) => ({ type: "string", description });
