const make = (fields, shape, raw = shape) => ({text:`{${fields}}`,shape,raw});
export const selectionCases = [];
for (let value = 0; value < 256; value++) {
  selectionCases.push(make(`"work_limit":"0","evidence_row":${value}`,value <= 63));
}
for (const token of ["-1","256","null","true",'"1"',"1.5"]) {
  selectionCases.push(make(`"work_limit":"0","evidence_row":${token}`,false));
}
for (const token of ["1.0","1e0","-0","1.00000000000000001",'1,"evidence_row":2']) {
  selectionCases.push(make(`"work_limit":"0","evidence_row":${token}`,true,false));
}
for (const value of ["0","1","4999999","5000000","5000001","9007199254740991",
  "9007199254740993","18446744073709551615"]) {
  selectionCases.push(make(`"work_limit":${JSON.stringify(value)}`,true));
}
for (const value of ["00","+1","-1","1\n","18446744073709551616",0,null]) {
  selectionCases.push(make(`"work_limit":${JSON.stringify(value)}`,false));
}
selectionCases.push(make('"work_limit":"0","extra":1',false),make('"evidence_row":1',false));
for (const text of ['[1,"0"]','null','1']) selectionCases.push({text,shape:false,raw:false});
