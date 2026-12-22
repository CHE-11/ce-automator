// Existing profiles may omit preferences that the engine supplies by default.
export function performanceFields(source: string) {
  const defaults = {
    interrupt:true, sensitivity:600, onset_ms:60, endpoint_ms:0, adaptive:true,
    commands:true, pace_ms:0, glide_ms:0, automation:true, cache_ms:500,
    reuse:true, validate_clicks:true, region:0, resolution:0, sequence:4,
  };
  const lines=source.split("\n");
  const header=lines.findIndex(line=>line.trim()==="[performance]");
  const end=header<0 ? -1 : lines.findIndex((line,i)=>i>header && line.trimStart().startsWith("["));
  const section=header<0 ? [] : lines.slice(header+1,end<0?undefined:end);
  const missing=Object.entries(defaults)
    .filter(([key])=>!section.some(line=>line.split("=")[0].trim()===key))
    .map(([key,value])=>key+" = "+String(value));
  if(header<0) return [...lines,"[performance]",...missing].join("\n");
  lines.splice(end<0?lines.length:end,0,...missing);
  return lines.join("\n");
}

// Only edit simple scalar entries. Full TOML parsing and validation stay in Rust.
export function routeFields(source: string) {
  let section = "";
  return source.split("\n").flatMap((line,index) => {
    const header = line.match(/^\[([\w.-]+)\]\s*$/);
    if(header) section = header[1];
    const match = line.match(/^([\w-]+)\s*=\s*("[^"\\]*"|true|false|\d+)\s*$/);
    if(!match || !section) return [];
    const [,key,raw] = match;
    return [{section,key,index,value:raw.startsWith('"') ? raw.slice(1,-1) : raw,raw}];
  });
}

export function editRoute(source:string, index:number, key:string, value:string, quoted:boolean) {
  const lines = source.split("\n");
  lines[index] = key+" = "+(quoted ? JSON.stringify(value) : value);
  return lines.join("\n");
}
