# -*- coding: utf-8 -*-
"""The parts of OBELISK-1, one entry per orderable part.

status  confirmed   pin numbers and pads were read from the maker's datasheet
        second      the datasheet could not be opened from here; the pin numbers
                    were compared with the KiCad 9 symbol library instead
        partly      the note says what is still open
        generic     a standard land pattern and one example part number

Most entries were checked in two earlier board projects of mine; the note says
what was compared then. No price is given: none was looked up for this board.
"""


def P(fp, mpn, desc, ds, status, note=''):
    return dict(fp='obelisk:' + fp, mpn=mpn, desc=desc, ds=ds, status=status, note=note)


QMTECH = 'https://github.com/ChinaQMTECH/QMTECH_XC7A75T-100T-200T_Core_Board'
YAGEO = 'https://www.yageo.com/upload/media/product/productsearch/datasheet/rchip/PYu-RC_Group_51_RoHS_L_12.pdf'

CATALOGUE = {
    'STRIP': P('PinHeader_2x32', '2 x 32 pin strip, 2.54 mm', 'Pin strip for the FPGA module, 2 x 32, 2.54 mm, pins 6 mm above a 2.5 mm base', QMTECH, 'confirmed',
               'pitch, pin numbers and row distance from the manual (figure 2-1) and the schematic of the module, both opened; the module is sold with bare holes: a 2 x 32 socket has to be soldered to its underside'),
    'ADM2587E': P('SOIC-20W', 'ADM2587EBRWZ', 'Isolated RS-485 transceiver with its own isolated supply, SOIC-20 wide',
                  'https://www.analog.com/media/en/technical-documentation/data-sheets/adm2582e-2587e.pdf', 'confirmed', 'Rev. H table 10, RW-20 drawing'),
    'MCP3208': P('SOIC-16', 'MCP3208-CI/SL', '12-bit converter, eight inputs, SPI, SOIC-16', 'https://ww1.microchip.com/downloads/en/DeviceDoc/21298e.pdf', 'second',
                 'the command bytes were taken from the Linux driver; check both against DS21298 before ordering'),
    'FLASH': P('SOIC-8', 'W25Q16JVSNIQ', 'SPI NOR flash, 16 Mbit, 3 V, SOIC-8, 150 mil', 'https://www.winbond.com/hq/product/code-storage-flash-memory/serial-nor-flash/?__locale=en&partNo=W25Q16JV', 'second',
               'the commands 02, 03, 05, 06 and 20 were taken from the Linux kernel; check both against the datasheet before ordering'),
    'REF': P('SOT-23', 'REF3030AIDBZR', '3.000 V reference, 0.2 %, SOT-23', 'https://www.ti.com/lit/ds/sbvs032h/sbvs032h.pdf', 'confirmed', 'one datasheet for the family; read for the REF3040: 1 IN, 2 OUT, 3 GND'),
    'REG5': P('SIP-3_R78', 'R-78HB5.0-0.5', 'Switching regulator module, 9 to 72 V in, 5 V 0.5 A, SIP-3', 'https://recom-power.com/pdf/Innoline/R-78HB-0.5.pdf', 'confirmed',
              'pinout, body and pin positions; the hole size is not in the datasheet, 1.0 mm as in the KiCad library'),
    'LDO33': P('SOT-223', 'AP2114H-3.3TRG1', 'Low-dropout regulator, 3.3 V 1 A, SOT-223', 'https://www.diodes.com/assets/Datasheets/AP2114.pdf', 'confirmed',
               '1 GND, 2 VOUT, 3 VIN, tab VOUT; the HA variant has another order and must not be fitted'),
    'OPTO': P('SMD-4_Opto', 'LTV-817S', 'Phototransistor optocoupler, 5 kV, SMD-4', 'https://www.tme.eu/Document/e5b4af2b19ab34bc5c7ad5f0378d6a5b/LTV-8X7%20series%20Rev.U.pdf', 'confirmed', 'pinout and land pattern'),
    'FUSE': P('Fuse_Nano2', '0451001.MRL', 'Fuse, 1 A very fast acting, 125 V', 'https://www.littelfuse.com/products/fuses-overcurrent-protection/fuses/surface-mount-fuses/nano-2-fuses/451/0451001', 'confirmed', 'pad layout'),
    'TVS33': P('D_SMB', 'SMBJ33A', 'TVS diode, 33 V stand-off, 53.3 V clamping, 600 W, SMB', 'https://www.littelfuse.com/products/overvoltage-protection/tvs-diodes/surface-mount/smbj/smbj33a', 'confirmed', 'ratings and pad dimensions'),
    'SCHOTTKY': P('D_SMA', 'SS16', 'Schottky diode, 60 V 1 A, SMA', 'https://www.vishay.com/docs/88746/ss12.pdf', 'confirmed', 'ratings and mounting pad layout'),
    'SM712': P('SOT-23', 'SM712.TCT', 'RS-485 surge protection, +12 V and -7 V, SOT-23', 'https://www.semtech.com/products/circuit-protection/esd-protection/sm712', 'confirmed', 'pinout'),
    'NPN': P('SOT-23', 'MMBTA06LT1G', 'NPN transistor, 80 V 500 mA, SOT-23', 'https://www.onsemi.com/pdf/datasheet/mmbta05lt1-d.pdf', 'confirmed', 'pinout'),
    'NFET': P('SOT-23', 'SI2302CDS-T1-GE3', 'N-channel MOSFET, 20 V, on at a 2.5 V gate, SOT-23', 'https://www.vishay.com/docs/68645/si2302cds.pdf', 'confirmed', 'pinout and gate threshold'),
    'BAV99': P('SOT-23', 'BAV99', 'Two switching diodes in series, 100 V 215 mA, SOT-23', 'https://assets.nexperia.com/documents/data-sheet/BAV99_SER.pdf', 'confirmed', 'pinout'),
    'DIODE': P('D_SOD-123', '1N4148W', 'Switching diode, 100 V 300 mA, SOD-123', 'https://www.diodes.com/assets/Datasheets/ds30086.pdf', 'confirmed', 'ratings'),
    'RELAY': P('Relay_G5V-2', 'G5V-2-H1 DC5', 'Signal relay, two changeover contacts, 5 V 30 mA coil', 'https://omronfs.omron.com/en_US/ecb/products/pdf/en-g5v_2.pdf', 'confirmed', 'terminal numbers, hole pattern and coil'),
    'KEYSW': P('KeySwitch_SK12', 'SK12BG13', 'Key-lock switch, 2 positions, key removable when off, logic-level contacts',
               'https://asset.conrad.com/media10/add/160267/c1/-/en/000704201DS01/datasheet-704201-nkk-switches-sk14dg30-key-switch-28-v-dcac-01-a-1-x-ononon-2-x-45-1-pcs.pdf', 'partly',
               'the hole coordinates are one reading of the drawing and have not been confirmed a second time'),
    'FERRITE': P('L_0603', 'BLM18HE152SN1D', 'Ferrite bead, 1.5 kohm at 100 MHz, 0603', 'https://www.murata.com/en-us/products/productdetail?partno=BLM18HE152SN1%23', 'generic'),
    'CBULK': P('CP_Radial_D8', 'EEU-FC1J470', 'Electrolytic capacitor, 47 uF 63 V, radial 8 mm', 'https://industrial.panasonic.com/cdbs/www-data/pdf/RDF0000/ABA0000C1209.pdf', 'generic', 'lead pitch 3.5 mm'),
    'LED_G': P('LED_0805', 'APT2012CGCK', 'LED, green, 0805', 'https://www.kingbrightusa.com/images/catalog/SPEC/APT2012CGCK.pdf', 'confirmed', 'polarity and solder pattern'),
    'LED_R': P('LED_0805', 'APT2012SURCK', 'LED, red, 0805', 'https://www.kingbrightusa.com/images/catalog/SPEC/APT2012SURCK.pdf', 'confirmed', 'polarity and solder pattern'),
    'LED_Y': P('LED_0805', 'APT2012SYCK', 'LED, yellow, 0805', 'https://www.kingbrightusa.com/images/catalog/SPEC/APT2012SYCK.pdf', 'confirmed', 'polarity and solder pattern'),
    'JUMPER': P('PinHeader_1x02', '2-pin strip with shunt', 'Pin strip 1 x 2, 2.54 mm, with a shunt', '', 'generic'),
    'HEADER3': P('PinHeader_1x03', '3-pin strip', 'Pin strip 1 x 3, 2.54 mm', '', 'generic'),
    'TP': P('TestPad_D1.5', '', 'Test pad, 1.5 mm', '', 'generic'),
    'R0805': P('R_0805', '', 'Resistor, 1 %, 0805', YAGEO, 'generic'),
    'R1206': P('R_1206', '', 'Resistor, 1 %, 1206, 0.25 W', YAGEO, 'generic'),
    'RSHUNT': P('R_0805', 'RG2012P-1370-B-T5', 'Thin-film resistor, 137 ohm, 0.1 %, 0805', 'https://www.susumu.co.jp/common/pdf/n_catalog_partition01_en.pdf', 'partly', 'the series was read; that this value is made was not'),
}
for _n in (2, 3, 5):
    CATALOGUE['TB%d' % _n] = P('MSTBA_%d' % _n, 'MSTBA 2,5/%d-G-5,08 + MSTB 2,5/%d-ST-5,08' % (_n, _n), 'Pluggable screw terminal, %d pole, 5.08 mm, header and plug' % _n,
                               'https://www.phoenixcontact.com/en-us/products/pcb-header-mstba-25-%d-g-508' % _n, 'partly',
                               'pitch, hole size and lengths from the product pages; the pin row agrees with the KiCad 9 footprint; the mated depth is not confirmed')
CAPS = {'10nF': ('C_0805', 'CL21B103KBANNNC', '10 nF 50 V X7R, 0805'), '100nF': ('C_0805', 'CL21B104KBCNNNC', '100 nF 50 V X7R, 0805'),
        '100nF 100V': ('C_0805', 'CL21B104KCFNNNE', '100 nF 100 V X7R, 0805'), '1uF': ('C_0805', 'CL21B105KAFNNNE', '1 uF 25 V X7R, 0805'),
        '10uF': ('C_1206', 'CL31A106KAHNNNE', '10 uF 25 V X5R, 1206')}
for _value, (_fp, _mpn, _desc) in CAPS.items():
    CATALOGUE['C_' + _value] = P(_fp, _mpn, 'Ceramic capacitor, ' + _desc, 'https://product.samsungsem.com/mlcc/' + _mpn[:-1] + '.do', 'generic')

# Not on the schematic, but needed to build one.
EXTRAS = [
    ('FPGA module', 1, 'QMTECH XC7A100T core board (XC7A100T-1FGG676C)', QMTECH),
    ('Socket for the module', 2, '2 x 32, 2.54 mm, 8.5 mm tall, soldered to the underside of the module', ''),
    ('Bare board', 1, '{w:g} x {h:g} mm, four layers, 1.6 mm, ENIG, black mask', ''),
    ('Carrier', 1, 'Plate with clips for 35 mm rail, and four M3 standoffs', ''),
]


def yageo(value, size='0805'):
    v = value.upper()
    unit = {'R': 'R', 'K': 'K', 'M': 'M'}[v[-1]]
    code = v[:-1].replace('.', unit) + (unit if '.' not in v else '')
    return 'RC%sFR-07%sL' % (size, code)
