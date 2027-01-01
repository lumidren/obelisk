# -*- coding: utf-8 -*-
"""OBELISK-1, part by part and pin by pin. The one source of the board.

Three circuits that share no copper:
  LOGIC   24 V input, 5 V and 3.3 V, the FPGA module, converter, flash, key
          switch, relay coil, and the eight loop inputs
  FIELD   four inputs and six outputs at 24 V, the contacts of the relay
  BUS     the field bus side of the RS-485 transceiver

The ports of the chip get their module pins here; build.py writes them out as
a pin map, a constraint file and a list for the microscope.
"""
import os
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import kit  # noqa: E402
from kit import NC, box  # noqa: E402
from parts import CATALOGUE, CAPS, yageo  # noqa: E402,F401
from module_pins import U2, U4  # noqa: E402

DATE, REV = '2027-01-01', 'A'
NOTE = 'Design for review. Not built, not measured. Do not order yet.'

# x of each optocoupler, mm; the module pin of each signal is chosen to match.
DO_X = [26.0 + 8.4 * i for i in range(6)]
DI_X = [90.0 + 9.0 * i for i in range(4)]
MODULE_AT = (118.0, 68.0)               # centre of the module, turned by half a turn

MCP3208 = box('MCP3208', 'U', [(i + 1, 'CH%d' % i) for i in range(8)],
              [(16, 'VDD'), (15, 'VREF'), (14, 'AGND'), (13, 'CLK'), (12, 'DOUT'), (11, 'DIN'), (10, 'CS'), (9, 'DGND')])
ADM2587E = box('ADM2587E', 'U', [(1, 'GND1'), (2, 'VCC'), (3, 'GND1'), (4, 'RXD'), (5, 'RE'), (6, 'DE'), (7, 'TXD'), (8, 'VCC'), (9, 'GND1'), (10, 'GND1')],
               [(20, 'GND2'), (19, 'VISOIN'), (18, 'A'), (17, 'B'), (16, 'GND2'), (15, 'Z'), (14, 'GND2'), (13, 'Y'), (12, 'VISOOUT'), (11, 'GND2')])
FLASH = box('W25Q16JV', 'U', [(1, 'CS'), (2, 'DO'), (3, 'WP'), (4, 'GND')], [(8, 'VCC'), (7, 'HOLD'), (6, 'CLK'), (5, 'DI')])
REG5 = box('R-78HB5.0-0.5', 'U', [(1, 'VIN'), (2, 'GND')], [(3, 'VOUT')])
LDO33 = box('AP2114H-3.3', 'U', [(3, 'VIN'), (1, 'GND')], [(2, 'VOUT'), (4, 'TAB')])
REF = box('REF3030', 'U', [(1, 'IN'), (3, 'GND')], [(2, 'OUT')])
OPTO = box('LTV-817S', 'U', [(1, 'A'), (2, 'K')], [(4, 'C'), (3, 'E')])
RELAY = box('G5V-2', 'K', [(1, 'COIL'), (16, 'COIL')], [(4, 'COM1'), (6, 'NC1'), (8, 'NO1'), (13, 'COM2'), (11, 'NC2'), (9, 'NO2')])
KEYSW = box('SK12', 'SW', [(1, 'COM')], [(2, 'ON'), (3, 'OFF'), ('M', 'BRACKET')])
BAV99 = box('BAV99', 'D', [(3, 'MID')], [(2, 'K'), (1, 'A')])


def strip(name, pins):
    """A 2 x 32 strip, named by what the module has on each pin."""
    return box(name, 'J', [(n, pins[n]) for n in range(1, 65, 2)], [(n, pins[n]) for n in range(2, 65, 2)])


def terminal(n):
    return box('Terminal_%d' % n, 'J', [], [(i + 1, str(i + 1)) for i in range(n)])


def strip_xy(header, n):
    """Board coordinates of a module pin: the module lies turned by half a turn."""
    import packages as P
    x, y = P.module_pin(header, n)
    return MODULE_AT[0] + P.MODULE_W / 2.0 - x, MODULE_AT[1] + P.MODULE_H / 2.0 - y


def nearest(header, taken, x, outer):
    """The free signal pin of the outer row that is closest to x."""
    pins = U2 if header == 'U2' else U4
    free = [n for n in range(7, 61) if n % 2 == outer and n not in taken and not pins[n].endswith('_VREF')]
    return min(free, key=lambda n: (abs(strip_xy(header, n)[0] - x), n))


def assign():
    """Port of the chip -> (module header, pin, FPGA ball, net)."""
    out, used = {}, {'U2': set(), 'U4': set()}

    def give(port, net, header, x):
        pins = U2 if header == 'U2' else U4
        n = nearest(header, used[header], x, 1 if header == 'U4' else 0)
        used[header].add(n)
        out[port] = (header, n, pins[n], net)
    for i, x in enumerate(DO_X):
        give('out_pins[%d]' % i, 'DO%d' % i, 'U4', x)
    give('wdt_heartbeat', 'HEARTBEAT', 'U4', 60.0)
    give('healthy', 'HEALTHY', 'U4', 60.0)
    for i, x in enumerate(DI_X):
        give('gpio_in[%d]' % i, 'DI%d' % i, 'U4', x)
    for port, net, x in (('rs485_de', 'BUS_DE', 78.0), ('rs485_tx', 'BUS_TX', 78.0), ('rs485_rx', 'BUS_RX', 78.0), ('spi_cs_n[0]', 'FLASH_CS', 90.0),
                         ('spi_miso', 'SPI_MISO', 96.0), ('spi_mosi', 'SPI_MOSI', 99.0), ('spi_sclk', 'SPI_SCLK', 102.0), ('spi_cs_n[1]', 'ADC_CS', 105.0),
                         ('key', 'KEY', 146.0), ('uart0_tx', 'CON_TX', 151.0), ('uart0_rx', 'CON_RX', 154.0)):
        give(port, net, 'U2', x)
    return out


class Sheet(object):
    def __init__(self):
        self.b = kit.Board('obelisk-1', 'OBELISK-1: DIN-rail controller', REV, DATE, 'lumidren', NOTE)
        b = self.b
        b.near, b.catalogue, b.claims, b.roles, b.connectors = {}, {}, [], {}, {}
        b.name, b.tagline = 'obelisk-1', 'Every layer. No black boxes.'

    def part(self, key, symbol, value, nets, near=None, role=None):
        c = CATALOGUE[key]
        p = self.b.add(symbol, value, nets, footprint=c['fp'], mpn=c['mpn'], desc=c['desc'])
        p.datasheet, p.key = c['ds'], key
        self.b.catalogue[p.ref] = key
        if near:
            self.b.near[p.ref] = near
        if role:
            self.b.roles[role] = p.ref
        return p

    def R(self, value, a, b, near=None, size='0805', role=None):
        p = self.part('R' + size, 'R', value, {1: a, 2: b}, near, role)
        p.mpn = yageo(value, size)
        return p

    def C(self, value, a, b, near=None, role=None):
        return self.part('C_' + value, 'C', value, {1: a, 2: b}, near, role)

    def Q(self, key, b, c, e, near=None, role=None):
        kind = 'NPN' if key == 'NPN' else 'NMOS'
        return self.part(key, kind, CATALOGUE[key]['mpn'].split('L')[0].split('C')[0], {1: b, 3: c, 2: e}, near, role)

    def D(self, key, symbol, cathode, anode, near=None, role=None):
        return self.part(key, symbol, CATALOGUE[key]['mpn'], {1: cathode, 2: anode}, near, role)

    def LED(self, key, name, anode, cathode, near=None, role=None):
        return self.part(key, 'LED', name, {1: cathode, 2: anode}, near, role)

    def terminal(self, role, title, pins):
        n = len(pins)
        p = self.part('TB%d' % n, terminal(n), title, dict((i + 1, net) for i, (_label, net) in enumerate(pins)), role=role)
        p.labels = [label for label, _net in pins]
        self.b.connectors[p.ref] = (title, p.labels)
        return p


def build():
    s = Sheet()
    b = s.b
    pinmap = assign()
    b.pinmap = pinmap

    # ---- supply -----------------------------------------------------------
    b.section('24 V INPUT', 'Fuse, surge clamp, series diode against reversed wires. A reversed supply blows the fuse through the clamp.')
    j = s.terminal('J_PWR', '24 V DC', [('+', '24V_IN'), ('0V', 'GND')])
    f = s.part('FUSE', 'F', '1 A fast', {1: '24V_IN', 2: '24V_FUSED'}, role='F1')
    s.D('TVS33', 'DZ', '24V_FUSED', 'GND', role='D_TVS')
    s.D('SCHOTTKY', 'DS', '+24V', '24V_FUSED', role='D_REV')
    s.part('CBULK', 'CP', '47uF 63V', {1: '+24V', 2: 'GND'}, role='C_BULK')
    b.section('5 V AND 3.3 V', 'One converter for the FPGA module alone, one for everything else. 3.3 V powers the peripherals, not the module.')
    u = s.part('REG5', REG5, 'R-78HB5.0-0.5', {1: '+24V', 2: 'GND', 3: '+5V_M'}, role='U_5M')
    s.C('100nF 100V', '+24V', 'GND', (u.ref, 1))
    s.C('10uF', '+5V_M', 'GND', (u.ref, 3))
    u = s.part('REG5', REG5, 'R-78HB5.0-0.5', {1: '+24V', 2: 'GND', 3: '+5V'}, role='U_5')
    s.C('100nF 100V', '+24V', 'GND', (u.ref, 1))
    s.C('10uF', '+5V', 'GND', (u.ref, 3))
    u = s.part('LDO33', LDO33, 'AP2114H-3.3', {1: 'GND', 2: '+3V3', 3: '+5V', 4: '+3V3'}, role='U_33')
    s.C('1uF', '+5V', 'GND', (u.ref, 3))
    s.C('10uF', '+3V3', 'GND', (u.ref, 4))
    led = s.LED('LED_G', 'POWER', '+3V3', 'PWR_K', role='LED_PWR')
    s.R('470R', 'PWR_K', 'GND', (led.ref, 1), role='R_PWR')

    # ---- module -------------------------------------------------------------
    b.section('FPGA MODULE', 'QMTECH XC7A100T core board, plugged in from above. Pin names are FPGA balls. Banks 34 and 35 run from the module\'s own 3.3 V.')
    for name, pins in (('U2', U2), ('U4', U4)):
        nets = {}
        for n in range(1, 65):
            nets[n] = 'GND' if pins[n] == 'GND' else '+5V_M' if pins[n] == 'VIN' else NC
        for _port, (header, n, _ball, net) in pinmap.items():
            if header == name:
                nets[n] = net
        p = s.part('STRIP', strip('Module_' + name, pins), 'MODULE ' + name, nets, role='J_' + name)
        for n in (63, 2):
            if pins[n] == 'VIN':
                s.C('10uF', '+5V_M', 'GND', (p.ref, n))
    b.section('FLASH AND CONSOLE', 'The flash holds the boot control blocks and both firmware images. The console is 3.3 V, 115200 baud.')
    u = s.part('FLASH', FLASH, 'W25Q16JV', {1: 'FLASH_CS', 2: 'SPI_MISO', 3: '+3V3', 4: 'GND', 5: 'SPI_MOSI', 6: 'SPI_SCLK', 7: '+3V3', 8: '+3V3'}, role='U_FLASH')
    s.C('100nF', '+3V3', 'GND', (u.ref, 8))
    s.R('10k', '+3V3', 'FLASH_CS', (u.ref, 1))
    p = s.part('HEADER3', terminal(3), 'CONSOLE', {1: 'GND', 2: 'CON_TX_R', 3: 'CON_RX'}, role='J_CON')
    s.R('470R', 'CON_TX', 'CON_TX_R', (p.ref, 2))
    s.R('10k', '+3V3', 'CON_RX', (p.ref, 3))
    b.connectors[p.ref] = ('CONSOLE 3.3 V', ['0V', 'TX', 'RX'])
    b.section('KEY SWITCH', 'Turned: the boot ROM takes an update. The key comes out only when it is off.')
    p = s.part('KEYSW', KEYSW, 'UPDATE', {1: '+3V3', 2: 'KEY_SW', 3: NC, 'M': 'GND'}, role='SW_KEY')
    s.R('1k', 'KEY_SW', 'KEY', (p.ref, 2))
    s.R('10k', 'KEY_SW', 'GND', (p.ref, 2))
    s.C('100nF', 'KEY', 'GND', (p.ref, 2))

    # ---- watchdog and relay ---------------------------------------------------
    b.section('WATCHDOG RELAY', 'Closes only while the heartbeat toggles AND the chip reports healthy. A heartbeat stuck high or low lets it drop: the capacitor passes changes, not levels.')
    d = s.part('BAV99', BAV99, 'BAV99', {1: 'GND', 2: 'ARM', 3: 'PUMP'}, role='D_PUMP')
    s.C('1uF', 'HEARTBEAT', 'PUMP', (d.ref, 3))
    q1 = s.Q('NFET', 'ARM', 'RELAY_LO', 'RELAY_MID', role='Q_ARM')
    s.C('1uF', 'ARM', 'GND', (q1.ref, 1), role='C_ARM')
    s.R('100k', 'ARM', 'GND', (q1.ref, 1), role='R_ARM')
    q2 = s.Q('NFET', 'HEALTHY', 'RELAY_MID', 'GND', role='Q_OK')
    s.R('10k', 'HEALTHY', 'GND', (q2.ref, 1))
    k = s.part('RELAY', RELAY, 'G5V-2-H1 DC5', {1: '+5V', 16: 'RELAY_LO', 4: 'VF', 6: NC, 8: 'VF_SAFE', 13: 'GND_FIELD', 11: 'OUT4', 9: NC}, role='K1')
    s.D('DIODE', 'D', '+5V', 'RELAY_LO', (k.ref, 16))
    led = s.LED('LED_Y', 'ARMED', 'ARMED_A', 'RELAY_LO', role='LED_ARM')
    s.R('1k', '+5V', 'ARMED_A', (led.ref, 2))

    # ---- outputs -----------------------------------------------------------------
    b.section('FIELD SUPPLY', 'A separate 24 V supply for the field side. VF_SAFE is VF behind the relay.')
    s.terminal('J_FLD', 'FIELD 24 V', [('+', 'VF'), ('0V', 'GND_FIELD')])
    s.C('100nF 100V', 'VF', 'GND_FIELD', role='C_FLD')
    s.terminal('J_OUTA', 'OUTPUTS', [('0', 'OUT0'), ('1', 'OUT1'), ('2', 'OUT2'), ('3', 'OUT3'), ('V+', 'VF_SAFE')])
    s.terminal('J_OUTB', 'ALARM', [('4', 'OUT4'), ('V+', 'VF'), ('5', 'OUT5')])
    b.section('OUTPUTS', 'Loads sit between V+ and an output, 100 mA each. Output 4, the alarm, has V+ before the relay, and the resting contact of the relay switches it on.')
    for i in range(6):
        plus = 'VF' if i == 4 else 'VF_SAFE'
        u = s.part('OPTO', OPTO, 'LTV-817S', {1: 'DO%d_A' % i, 2: 'GND', 3: 'DO%d_E' % i, 4: 'VF'}, role='U_DO%d' % i)
        s.R('470R', 'DO%d' % i, 'DO%d_A' % i, (u.ref, 1))
        q = s.Q('NPN', 'DO%d_B' % i, 'OUT%d' % i, 'GND_FIELD', role='Q_DO%d' % i)
        s.R('4.7k', 'DO%d_E' % i, 'DO%d_B' % i, (u.ref, 3), '1206')
        s.R('10k', 'DO%d_B' % i, 'GND_FIELD', (q.ref, 1))
        s.D('SCHOTTKY', 'DS', plus, 'OUT%d' % i, role='D_DO%d' % i)
        led = s.LED('LED_R' if i == 4 else 'LED_G', 'OUT %d' % i, 'DO%d_L' % i, 'OUT%d' % i, role='LED_DO%d' % i)
        s.R('10k', plus, 'DO%d_L' % i, (led.ref, 2))

    # ---- inputs ----------------------------------------------------------------------
    b.section('INPUTS', '24 V between an input and 0V. About 4 mA.')
    s.terminal('J_IN', 'INPUTS', [('0', 'IN0'), ('1', 'IN1'), ('2', 'IN2'), ('3', 'IN3'), ('0V', 'GND_FIELD')])
    for i in range(4):
        u = s.part('OPTO', OPTO, 'LTV-817S', {1: 'DI%d_A' % i, 2: 'GND_FIELD', 3: 'DI%d' % i, 4: '+3V3'}, role='U_DI%d' % i)
        led = s.LED('LED_G', 'IN %d' % i, 'DI%d_L' % i, 'DI%d_A' % i, role='LED_DI%d' % i)
        s.R('4.7k', 'IN%d' % i, 'DI%d_L' % i, (led.ref, 2), '1206')
        s.D('DIODE', 'D', 'DI%d_L' % i, 'GND_FIELD', (led.ref, 2))
        s.R('4.7k', 'DI%d' % i, 'GND', (u.ref, 3))

    # ---- loops ------------------------------------------------------------------------
    b.section('CONVERTER', 'Twelve bits against a 3.000 V reference.')
    adc = s.part('MCP3208', MCP3208, 'MCP3208', dict([(i + 1, 'AI%d_F' % i) for i in range(8)] + [(9, 'GND'), (10, 'ADC_CS'), (11, 'SPI_MOSI'), (12, 'SPI_MISO'), (13, 'SPI_SCLK'),
                                                     (14, 'GND'), (15, 'VREF'), (16, '+3V3')]), role='U_ADC')
    s.C('100nF', '+3V3', 'GND', (adc.ref, 16))
    s.R('10k', '+3V3', 'ADC_CS', (adc.ref, 10))
    r = s.part('REF', REF, 'REF3030', {1: '+3V3', 2: 'VREF', 3: 'GND'}, role='U_REF')
    s.C('100nF', '+3V3', 'GND', (r.ref, 1))
    s.C('1uF', 'VREF', 'GND', (r.ref, 2))
    b.section('LOOP INPUTS', '4 to 20 mA across 137 ohm to 0V: 3.000 V are 21.9 mA. Not isolated. 24 V straight onto an input overheats its resistor.')
    for k_, name in ((0, 'J_AIA'), (4, 'J_AIB')):
        s.terminal(name, 'LOOPS %d-%d' % (k_ + 1, k_ + 4), [(str(i + 1), 'AI%d' % i) for i in range(k_, k_ + 4)] + [('0V', 'GND')])
    for i in range(8):
        r = s.part('RSHUNT', 'R', '137R 0.1%', {1: 'AI%d' % i, 2: 'GND'}, role='R_AI%d' % i)
        d = s.part('BAV99', BAV99, 'BAV99', {1: 'GND', 2: '+3V3', 3: 'AI%d_F' % i}, role='D_AI%d' % i)
        s.R('1k', 'AI%d' % i, 'AI%d_F' % i, (r.ref, 1), role='RS_AI%d' % i)
        s.C('100nF', 'AI%d_F' % i, 'GND', (d.ref, 3), role='C_AI%d' % i)

    # ---- bus --------------------------------------------------------------------------------
    b.section('FIELD BUS', 'Isolated RS-485. The receiver is off while the driver is on. The jumper adds 120 ohm at the end of a line.')
    u = s.part('ADM2587E', ADM2587E, 'ADM2587E', {1: 'GND', 2: '+3V3', 3: 'GND', 4: 'BUS_RX', 5: 'BUS_DE', 6: 'BUS_DE', 7: 'BUS_TX', 8: '+3V3', 9: 'GND', 10: 'GND',
                                                 11: 'GND_BUS', 12: 'VISO', 13: 'BUS_A', 14: 'GND_BUS', 15: 'BUS_B', 16: 'GND_BUS', 17: 'BUS_B', 18: 'BUS_A', 19: 'VISO_IN', 20: 'GND_BUS'}, role='U_485')
    s.C('10uF', '+3V3', 'GND', (u.ref, 8))
    s.C('100nF', '+3V3', 'GND', (u.ref, 2))
    s.C('100nF', '+3V3', 'GND', (u.ref, 8))
    s.R('10k', '+3V3', 'BUS_RX', (u.ref, 4))
    # 4.7 k: stronger than a pull-up inside the FPGA, which may be on while the chip loads
    s.R('4.7k', 'BUS_DE', 'GND', (u.ref, 6))
    s.C('100nF', 'VISO', 'GND_BUS', (u.ref, 12))
    s.C('10uF', 'VISO', 'GND_BUS', (u.ref, 12))
    s.part('FERRITE', 'L', '1.5k at 100 MHz', {1: 'VISO', 2: 'VISO_IN'}, (u.ref, 19))
    s.C('100nF', 'VISO_IN', 'GND_BUS', (u.ref, 19))
    s.C('10nF', 'VISO_IN', 'GND_BUS', (u.ref, 19))
    j = s.terminal('J_BUS', 'FIELD BUS', [('A', 'BUS_A'), ('B', 'BUS_B'), ('0V', 'GND_BUS')])
    s.part('SM712', 'SM712', 'SM712', {1: 'BUS_A', 2: 'BUS_B', 3: 'GND_BUS'}, role='D_BUS')
    p = s.part('JUMPER', 'JPC', 'TERMINATION', {1: 'BUS_A', 2: 'BUS_T'}, role='JP_TERM')
    p.shunt = True
    s.R('120R', 'BUS_T', 'BUS_B', (p.ref, 2))

    b.section('TEST PADS', '')
    for net, name in (('+24V', '24V'), ('+5V', '5V'), ('+5V_M', '5V M'), ('+3V3', '3V3'), ('VREF', 'VREF'), ('GND', '0V')):
        p = b.add('TP', name, {1: net}, footprint='obelisk:TestPad_D1.5', desc='Test pad')
        p.datasheet, p.key = '', 'TP'
        b.catalogue[p.ref] = 'TP'
        b.roles['TP_' + name] = p.ref

    field = ['VF', 'VF_SAFE', 'GND_FIELD'] + ['OUT%d' % i for i in range(6)] + ['IN%d' % i for i in range(4)]
    field += ['DO%d_%s' % (i, x) for i in range(6) for x in 'EBL'] + ['DI%d_%s' % (i, x) for i in range(4) for x in 'AL']
    b.domains = {'FIELD': field, 'BUS': ['GND_BUS', 'VISO', 'VISO_IN', 'BUS_A', 'BUS_B', 'BUS_T']}
    claims(b)
    return b


def on(b, net):
    return sorted((p.ref, pin) for p in b.parts for pin, n in p.nets.items() if n == net)


def claims(b):
    """Statements about the netlist that the build checks. The copper check then shows that the copper is the netlist."""
    r, part = b.roles, dict((p.ref, p) for p in b.parts)
    side = {}
    for name, nets in b.domains.items():
        for n in nets:
            side[n] = name
    dom = lambda n: side.get(n, 'LOGIC')  # noqa: E731
    bridges = set(p.key for p in b.parts if len(set(dom(n) for n in p.nets.values() if n != NC)) > 1)
    say = b.claims.append
    say(('Only the optocouplers, the relay and the RS-485 transceiver touch two of the three circuits', bridges == {'OPTO', 'RELAY', 'ADM2587E'}))
    loads = [i for i in range(6) if i != 4]
    say(('The V+ of every output except the alarm comes through the closed contact of the relay',
         on(b, 'VF_SAFE') and (r['K1'], '8') in on(b, 'VF_SAFE') and all(part[r['D_DO%d' % i]].nets['1'] == 'VF_SAFE' for i in loads)
         and not any(x[0].startswith('J') and part[x[0]].key == 'TB3' for x in on(b, 'VF_SAFE'))))
    say(('The resting contact of the relay switches the alarm on without the chip', part[r['K1']].nets['11'] == 'OUT4' and part[r['K1']].nets['13'] == 'GND_FIELD'))
    coil = on(b, 'RELAY_LO')
    say(('Coil current has one way to ground: through both transistors', set(x for x in coil if part[x[0]].key == 'NFET') == {(r['Q_ARM'], '3')}
         and on(b, 'RELAY_MID') == sorted([(r['Q_ARM'], '2'), (r['Q_OK'], '3')])))
    say(('The gate that arms the relay is charged only through the capacitor of the heartbeat',
         sorted(part[x[0]].key for x in on(b, 'ARM')) == ['BAV99', 'C_1uF', 'NFET', 'R0805'] and sorted(part[x[0]].key for x in on(b, 'PUMP')) == ['BAV99', 'C_1uF']))
    say(('The receiver enable and the driver enable of the bus are one net', part[r['U_485']].nets['5'] == part[r['U_485']].nets['6'] == 'BUS_DE'))
    say(('The FPGA module has a 5 V converter of its own', sorted(set(part[x[0]].key for x in on(b, '+5V_M'))) == ['C_10uF', 'REG5', 'STRIP', 'TP']))
    used = [(h, n) for h, n, _ball, _net in b.pinmap.values()]
    say(('Every port of the chip that the board uses has its own module pin', len(used) == len(set(used)) and all(part[r['J_' + h]].nets[str(n)] == net for h, n, _b, net in b.pinmap.values())))


if __name__ == '__main__':
    d = build()
    print('%d parts, %d nets, problems: %s' % (len(d.parts), len(d.nets()), d.check() or 'none'))
    for text, ok in d.claims:
        print('PASS' if ok else 'FAIL', text)
    for port, where in d.pinmap.items():
        print('%-14s %s pin %2d  ball %-5s net %s' % ((port,) + where))
