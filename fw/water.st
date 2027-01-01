(* The control program of the water plant.

   Levels are held between two marks, chlorine follows the transfer flow.
   Every level transmitter is watched in two ways:
     - its current must stay inside 3.6 to 21 mA;
     - over each minute, the level must change by what the flow meters say
       went in and out. A transmitter that is stuck or jumps fails this.
   If a level cannot be trusted, everything that depends on it stops and
   stays stopped until an operator presses reset.

   Two things come over the field bus: the chlorine the operator asks for,
   and the position of V-101. The bus is a convenience: without it the plant
   runs on with the last good target, and the alarm says so. *)
PROGRAM water
VAR
    start    AT %IX0.0 : BOOL;
    reset    AT %IX0.1 : BOOL;
    lt101    AT %IW1 : INT;      (* loop currents in microamperes *)
    lt201    AT %IW2 : INT;
    ft100    AT %IW3 : INT;
    ft101    AT %IW4 : INT;
    ft301    AT %IW5 : INT;
    at201    AT %IW6 : INT;
    pt301    AT %IW7 : INT;
    intake   AT %IX8.0 : BOOL;   (* the intake station answers *)
    panel    AT %IX8.1 : BOOL;   (* the operator panel answers *)
    position AT %IW9 : INT;      (* V-101, thousandths open *)
    wanted   AT %IW10 : INT;     (* chlorine, hundredths of a milligram per litre *)

    v101     AT %QX0.0 : BOOL;
    p101     AT %QX0.1 : BOOL;
    p201     AT %QX0.2 : BOOL;
    p301     AT %QX0.3 : BOOL;
    alarm    AT %QX0.4 : BOOL;
    rate     AT %QW1 : INT;      (* dosing, thousandths, for display *)
    trouble  AT %QW2 : INT;      (* 1 raw level, 2 clear level, 4 flow meters, 8 chlorine, 16 valve, 32 bus *)

    raw, clear : REAL;           (* metres *)
    q_in, q_tr, q_out : REAL;    (* litres per second *)
    cl : REAL;                   (* milligrams per litre *)
    target : REAL := 0.5;        (* milligrams per litre *)
    dose : REAL;
    owed : INT;                  (* thousandths of a dosing pulse not given yet *)

    fill, transfer, running : BOOL;
    raw_bad, clear_bad, flow_bad, cl_bad, valve_bad : BOOL;
    raw_wire   : TON;
    clear_wire : TON;
    flow_wire  : TON;
    cl_wire    : TON;
    valve_late : TON;
    bus_lost   : TON;

    minute : TON;
    first : BOOL := TRUE;
    raw_0, clear_0 : REAL;       (* levels when the minute began *)
    raw_v, clear_v : REAL;       (* net litres since then *)
    off : REAL;
END_VAR
    raw   := INT_TO_REAL(lt101 - 4000) / 16000.0 * 3.0;
    clear := INT_TO_REAL(lt201 - 4000) / 16000.0 * 3.0;
    q_in  := INT_TO_REAL(ft100 - 4000) / 1600.0;
    q_tr  := INT_TO_REAL(ft101 - 4000) / 1600.0;
    q_out := INT_TO_REAL(ft301 - 4000) / 1600.0;
    cl    := INT_TO_REAL(at201 - 4000) / 8000.0;

    IF reset THEN
        raw_bad := FALSE; clear_bad := FALSE; flow_bad := FALSE; cl_bad := FALSE; valve_bad := FALSE;
        first := TRUE;
    END_IF;

    (* Broken wires and short circuits. *)
    raw_wire(IN := lt101 < 3600 OR lt101 > 21000, PT := T#500ms);
    clear_wire(IN := lt201 < 3600 OR lt201 > 21000, PT := T#500ms);
    flow_wire(IN := ft100 < 3600 OR ft100 > 21000 OR ft101 < 3600 OR ft101 > 21000
                 OR ft301 < 3600 OR ft301 > 21000, PT := T#500ms);
    cl_wire(IN := at201 < 3600 OR at201 > 21000, PT := T#500ms);
    IF raw_wire.Q THEN raw_bad := TRUE; END_IF;
    IF clear_wire.Q THEN clear_bad := TRUE; END_IF;
    IF flow_wire.Q THEN flow_bad := TRUE; END_IF;
    IF cl_wire.Q THEN cl_bad := TRUE; END_IF;

    (* The balance of each tank over a minute. 2 and 3 square metres. *)
    raw_v := raw_v + (q_in - q_tr) * 0.1;
    clear_v := clear_v + (q_tr - q_out) * 0.1;
    minute(IN := NOT minute.Q, PT := T#1m);
    IF minute.Q OR first THEN
        IF NOT first THEN
            off := raw - raw_0 - raw_v / 2000.0;
            IF off > 0.05 OR off < -0.05 THEN raw_bad := TRUE; END_IF;
            off := clear - clear_0 - clear_v / 3000.0;
            IF off > 0.05 OR off < -0.05 THEN clear_bad := TRUE; END_IF;
        END_IF;
        raw_0 := raw; clear_0 := clear;
        raw_v := 0.0; clear_v := 0.0;
        first := FALSE;
    END_IF;

    (* V-101 takes 8 s from end to end. One that is not there after 20 s is
       stuck, and then only somebody at the valve can help. *)
    valve_late(IN := intake AND ((v101 AND position < 900) OR (NOT v101 AND position > 100)), PT := T#20s);
    IF valve_late.Q THEN valve_bad := TRUE; END_IF;
    bus_lost(IN := NOT intake OR NOT panel, PT := T#10s);

    IF start THEN running := TRUE; END_IF;

    (* Raw tank: fill between 1.2 and 2.2 m. *)
    IF raw < 1.2 THEN fill := TRUE; ELSIF raw > 2.2 THEN fill := FALSE; END_IF;
    v101 := running AND fill AND NOT raw_bad AND NOT flow_bad;

    (* Clear well: fill between 1.4 and 2.3 m, never from an empty raw tank. *)
    IF clear < 1.4 THEN transfer := TRUE; ELSIF clear > 2.3 THEN transfer := FALSE; END_IF;
    p101 := running AND transfer AND raw > 0.4 AND NOT raw_bad AND NOT clear_bad AND NOT flow_bad;

    (* Chlorine: the target in the transfer flow, corrected by what is measured
       in the clear well. Full rate is 10 mg per second. A target outside 0.2
       to 0.8 mg/l is ignored, whoever it comes from. *)
    IF panel AND wanted >= 20 AND wanted <= 80 THEN target := INT_TO_REAL(wanted) / 100.0; END_IF;
    dose := q_tr * target;
    IF NOT cl_bad THEN dose := dose + q_tr * (target - cl); END_IF;
    IF dose < 0.0 THEN dose := 0.0; END_IF;
    IF dose > 10.0 THEN dose := 10.0; END_IF;
    IF p101 AND q_tr > 0.5 AND NOT cl_bad THEN rate := REAL_TO_INT(dose * 100.0); ELSE rate := 0; END_IF;
    (* The dosing pump gives one full stroke per scan or none. Strokes are
       spread so that their average is the rate. *)
    owed := owed + rate;
    p201 := owed >= 1000;
    IF p201 THEN owed := owed - 1000; END_IF;

    (* The town gets water as long as there is some we can vouch for. *)
    p301 := running AND clear > 0.4 AND NOT clear_bad;

    trouble := 0;
    IF raw_bad THEN trouble := trouble + 1; END_IF;
    IF clear_bad THEN trouble := trouble + 2; END_IF;
    IF flow_bad THEN trouble := trouble + 4; END_IF;
    IF cl_bad THEN trouble := trouble + 8; END_IF;
    IF valve_bad THEN trouble := trouble + 16; END_IF;
    IF bus_lost.Q THEN trouble := trouble + 32; END_IF;
    alarm := trouble <> 0;
END_PROGRAM
