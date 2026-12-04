def plain: if type == "object" then (if has("map") then (.map | map({key: .[0], value: (.[1] | plain)}) | from_entries)
  elif has("list") then (.list | map(plain))
  else (to_entries[0].value | if type == "object" or type == "array" then plain else . end) end)
  elif . == "null" then null else . end;
