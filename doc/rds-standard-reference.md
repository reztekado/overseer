# RDS standard reference (IEC 62106)

Dec 31, 2026

This reference gives the technical facts of all eight parts of IEC 62106 in our own words, for use when we write the overseer RDS code. IEC has the copyright of the standard. Thus, open the applicable part before you make a final decision, and do not put the PDF files or their text in a code repository.

References have the form **P2 7.5.1**: part 2, clause 7.5.1. **T** is a table and an **Annex** letter is an annex. Hexadecimal values start with 0x. Bit 0 is the least significant bit.

## Editions used

| Part | Edition used | Subject |
| --- | --- | --- |
| 1 | 2018, ed. 1 | Modulation and baseband coding |
| 2 | 2021, ed. 2 | Groups, features, RDS2 and file transfer |
| 3 | 2018, ed. 1 | Registration of Open Data Applications (ODA) |
| 4 | 2018, ed. 1 | Code tables: countries, characters, programme types |
| 5 | 2018, ed. 1 | Receiver marking and profiles |
| 6 | 2023, ed. 2 | Public ODAs: RT+, eRT, AF, logo, slideshow, internet |
| 9 | 2021, ed. 1 | RBDS, the North American variant |
| 10 | 2021, ed. 1 | UECP, the encoder protocol |

- Parts 7 and 8 do not exist. The RDS Forum confirms this list.
- The series replaces IEC 62106:2015. The source also contains part 6:2018, which part 6:2023 replaces.
- We examined the IEC page of each part on 2026-12-31. No page shows a newer edition. The section “Edition check” gives the full list.
- The RDS Forum sent an updated draft of the full standard to IEC (R22/039\_1). The file has a password and is not a published edition.
- The Traffic Message Channel (TMC) messages are in ISO 14819, which we do not have.

## Limits to measure

These are the values that a transmitter measurement can compare with a limit.

| Quantity | Limit or value | Type | Source |
| --- | --- | --- | --- |
| RDS subcarrier, stereo | 3 × pilot; pilot 19 kHz ±2 Hz, thus 57 kHz ±6 Hz | Required | P1 4.2 |
| RDS subcarrier, mono | 57 kHz ±6 Hz | Required | P1 4.2 |
| Phase to the third harmonic of the pilot | 0° or 90°, ±10° | Required | P1 4.4 |
| RDS deviation (stream 0) | 1.5 kHz minimum; 2 kHz best | Recommended | P1 4.5 |
| Total MPX deviation | ±75 kHz maximum | Required | P1 4.5 |
| Data rate | 1187.5 bit/s ±0.125 bit/s | Required | P1 4.7 |
| Group rate | 11.418 groups/s, 87.58 ms for each group | Calculated | P1 5.1 |
| PS | 8 characters, static | Required (not in RBDS) | P2 5.9 |
| CT minute edge | Within ±0.2 s of the end of the 4A group | Required | P2 6.5 |
| CT rate | One 4A group each minute | Required if CT is used | P2 6.5 |
| ECC (group 1A) | At least once each minute | Required | P2 7.1.3 |
| Group 1A with linkage | At least each 5 s | Required | P2 Annex A |
| AID (group 3A) | At least each 5 s; 10 s for RT+ and eRT | See the errors section | P2 4.1, P6 |
| EON full cycle | Less than 2 min | Required | P2 5.5 |
| TA start burst | Up to eight 14B groups, four minimum, 4/s or more | Required | P2 7.6.3 |
| TMC load | 25 % of the groups maximum | Recommended | P2 8 |

**The 1.0 to 7.5 kHz range in Desvio75 comes from ITU-R BS.643-4, not from IEC 62106.** Annex 1 (1.3) gives it as the range that a decoder must accept. Annex 2 (2) also calls it the specified range at the transmitter, with 1 kHz as the minimum. IEC 62106-1 recommends 1.5 kHz or more, and 2 kHz is best. ITU-R recommends a nominal ±2 kHz for each subcarrier, and says that ±1.2 kHz is used in practice for stream 0.

Our recommendation for overseer: show less than 1.5 kHz as a warning (IEC), and less than 1.0 kHz or more than 7.5 kHz as out of the ITU-R range.

## Brazil: Anatel rules (information only)

Ato 8104 of 10 June 2022, Anexo III, is the Brazilian RDS rule. It has been in force since 1 August 2022. It refers to EN 50067, the ancestor of IEC 62106, and not to IEC 62106. EN 50067 is obsolete. Thus, overseer uses the current standard, IEC 62106, for all RDS checks and has no Anatel RDS profile (project decision, 2026-12-31). This section shows only the differences.

| Subject | Anatel (Ato 8104) | IEC 62106 |
| --- | --- | --- |
| Subcarrier and data rate | 57 kHz ±6 Hz; 1187.5 ±0.125 bit/s | Same |
| Phase | ±10° | Same |
| RDS level | No separate limit; the limits for secondary channels apply | 1.5 kHz minimum recommended |
| Reserved band | 57 ±2.5 kHz is for RDS | No equivalent rule |
| CT minute edge | Within 0.1 s | Within 0.2 s |
| CT not accurate | Send zero | Do not send CT |
| CT offset | −12 h to +12 h | ±15.5 h in the coding |
| Dynamic PS | Tolerated, 4 s or more between changes | Not permitted |
| PIN in group 1A | Used | Removed; bits are reserved |
| MS and full DI | Used | Removed; only the PTYI bit stays |
| Language codes, TMC | Language codes not used; TMC not specified | TMC is a public ODA |
| PI | Assigned by Anatel or an accredited entity | Assigned by the national authority |

**Secondary channel limits (Anexo I, 1.1.8)**

- Subcarriers are between 20 and 99 kHz in mono, and between 53 and 99 kHz in stereo.
- The sum of the secondary channels is 30 % maximum in mono, and 20 % maximum in stereo.
- The sum of the subcarriers above 75 kHz is 10 % maximum.
- With stereo and subcarriers from 53 to 99 kHz, the peaks can go to 110 % (82.5 kHz).

**Rates in Anexo III** (each second): PI, PTY and TP 11.4; PS 1; AF 4; TA 4; DI 1; MS 4; RT 0.2; EON up to 2.

- Four 0A groups each second are recommended, and two are the minimum for a full PS.
- A RadioText of 64 characters in 5 s needs 3.2 type 2A groups each second.
- Do not mix 2A and 2B groups.

**Codes for Brazil:** the PI country nibble is B, C, D or 3 and the ECC is A2 (P4 T2). The Anatel text does not give an ECC.

**Not confirmed:** the Apêndice of Ato 8104 (PI and Portuguese PTY tables) was not in the text that we could read. Anatel [prepares a revision of Ato 8104](https://tudoradio.com/noticias/ver/35260-anatel-prepara-revisao-do-ato-8104-com-avancos-no-rds-e-preve-discussoes-sobre-radio-30) that includes RDS. The article of August 2026 gives no date for it.

## Radio layer (part 1)

RDS is double-sideband AM with a suppressed carrier, which is the same as 2-PSK with ±90° (P1 4.6). The frequency range is 64.0 to 108.0 MHz.

| Stream | Subcarrier | Relation to the pilot | Symbol phase shift |
| --- | --- | --- | --- |
| 0 (RDS) | 57 kHz | 3 × | 0 |
| 1 (RDS2) | 66.5 kHz | 3.5 × | 1/2 symbol |
| 2 (RDS2) | 71.25 kHz | 3.75 × | 1/4 symbol |
| 3 (RDS2) | 76 kHz | 4 × | 3/4 symbol |

- Streams 1 to 3 are locked to stream 0 and are in phase with it. All have zero phase together each 4/19 ms (P1 4.4).
- The symbol phase shifts decrease the total peak deviation of four streams from factor 4 to factor 3 (P1 4.10).
- The data clock is the 57 kHz subcarrier divided by 48. All streams use the same rate (P1 4.7).
- 61.75 kHz is not used. Avoid changes in the use of streams 1 to 3 (P1 6).

**Differential coding (P1 4.8).** Output bit = input bit XOR previous output bit. The decoder calculates the XOR of two successive bits. Thus, the polarity of the signal has no effect.

**Pulse shape (P1 4.9).** Each bit is a biphase symbol: logic 1 is an impulse, then a negative impulse half a bit later. Logic 0 is the inverse. The transmitter and the receiver use the same filter:

```latex
H(f) = \cos\left(\frac{\pi f t_d}{4}\right) \quad \text{for } 0 \le f \le \frac{2}{t_d}, \qquad t_d = \frac{1}{1187.5}\ \text{s}
```

The filter is zero above 2375 Hz. The two filters together give a 100 % cosine roll-off.

## Blocks, checkwords and synchronization (part 1)

A group has 104 bits: four blocks of 26 bits. Each block has 16 information bits, then 10 check bits. The most significant bit is first, and there are no gaps (P1 5.1).

```latex
g(x) = x^{10} + x^8 + x^7 + x^5 + x^4 + x^3 + 1 \quad (\text{0x5B9})
```

The checkword is the remainder of (information × x¹⁰) divided by g(x), plus (XOR) the offset word. Two conventions for the syndrome are in the standard. Do not mix them.

| Offset | Block | Offset word (Annex A) | Syndrome, matrix (Annex B) | Syndrome, divider (Annex C) |
| --- | --- | --- | --- | --- |
| A | 1 | 0x0FC | 0x3D8 | 0x17F |
| B | 2 | 0x198 | 0x3D4 | 0x00E |
| C | 3, version A | 0x168 | 0x25C | 0x12F |
| C′ | 3, version B | 0x350 | 0x3CC | 0x2EC |
| D | 4 | 0x1B4 | 0x258 | 0x297 |

Offset E (zero), for the old MMBS system in the USA, is discontinued.

**Error performance (P1 5.2):**

- Detects all errors of one or two bits, and all bursts of 10 bits or less.
- Detects approximately 99.8 % of bursts of 11 bits, and 99.9 % of longer bursts.
- Can correct one burst of 5 bits or less in a block.

**Parity-check matrix (Annex B).** The first 10 rows are the identity matrix. The next 16 rows are:

```
1011011100  0101101110  0010110111  1010000111
1110011111  1100010011  1101010101  1101110110
0110111011  1000000001  1111011100  0111101110
0011110111  1010100111  1110001111  1100011011
```

**Divider method (Annex C).** The code is shortened from 341 bits. The input is multiplied by x³²⁵ mod g(x) = 1100011011.

**Test vectors** (calculated and correct in our check):

| Information | Checkword without offset | With offset B |
| --- | --- | --- |
| 0x0001 | 0110111001 | 0000100001 |
| 0xFFFF | 0011001101 | 0101010101 |

**Synchronization (Annex C):**

1. Calculate the syndrome at each bit.
2. Lock when two valid offsets are in the correct sequence, n × 26 bits apart.
3. Use a flywheel. Random data gives a false lock condition approximately each 6 s.
4. Decide on loss of lock from the errors in up to 50 blocks.
5. A known PI that moves by one bit shows a clock slip.

The blocks of streams 1 to 3 are aligned with stream 0 (P1 5.3).

## Group structure (part 2)

| Group | Block 1 | Block 2 | Block 3 | Block 4 | Free bits |
| --- | --- | --- | --- | --- | --- |
| Version A | PI | Header + 5 bits | 16 bits | 16 bits | 37 |
| Version B | PI | Header + 5 bits | PI again (offset C′) | 16 bits | 21 |
| Type C | Function header (8 bits) + 8 bits | 16 bits | 16 bits | 16 bits | 56 |

**Block 2 of versions A and B (P2 4.2):**

| Bits | 15–12 | 11 | 10 | 9–5 | 4–0 |
| --- | --- | --- | --- | --- | --- |
| Content | Group type 0–15 | B0: 0 = A, 1 = B | TP | PTY | Depends on the group |

**Use of the group types (P2 T2):**

| Group | Use | Group | Use |
| --- | --- | --- | --- |
| 0A, 0B | Basic tuning: PS, TA, AF, PTYI | 8A | ODA (TMC) |
| 1A | ECC, linkage actuator | 9A | ODA (formerly EWS) |
| 1B | ODA | 10A | PTYN |
| 2A, 2B | RadioText | 10B, 11A to 13B | ODA |
| 3A | ODA identification (AID) | 14A, 14B | EON |
| 3B, 4B, 5A to 7B | ODA | 15A | Long PS |
| 4A | Clock time | 15B | Fast tuning: TA, PTYI |
| 8B, 9B | ODA |  |  |

## Bit layouts of the groups (part 2, clause 6)

### 0A and 0B: basic tuning

| Field | Position |
| --- | --- |
| TA | Block 2, bit 4 |
| Reserved (formerly MS) | Block 2, bit 3 |
| DI bit | Block 2, bit 2 |
| Segment address, 0 to 3 | Block 2, bits 1–0 |
| Two AF codes | Block 3 (0A only) |
| Two PS characters | Block 4 |

The segment also selects the DI bit: segment 0 = d3, 1 = d2, 2 = d1, 3 = d0. Only d3 has a use: PTYI, where 1 is a dynamic PTY. The bits d0 to d2 are reserved.

### 1A: slow labelling

Block 3: bit 15 is the linkage actuator (LA), and bits 14–12 are the variant. Block 4 is reserved (formerly PIN).

| Variant | Bits 11–0 |
| --- | --- |
| 0 | Bits 11–8 reserved, bits 7–0 ECC |
| 1 to 5 | Reserved |
| 6 | For the broadcaster only |
| 7 | Identification of the emergency warning channel |

### 2A and 2B: RadioText

- Block 2: bit 4 is the A/B flag, and bits 3–0 are the segment address.
- 2A has 4 characters in blocks 3 and 4 (64 maximum). 2B has 2 characters in block 4 (32 maximum).
- End a shorter text with 0x0D. Use 0x0A for a preferred line break.
- Start a new text at segment 0 and change the A/B flag. Send each text two times or more.
- To clear the display, send an empty text with 0x0D and change the flag.
- A receiver shows a space for an unknown character.

### 3A: ODA identification

- Block 2 bits 4–0: the group type that carries the application, as type (4 bits) and version (1 bit).
- Block 3: 16 bits of application data. Block 4: the AID.
- Code 00000: no related group. Code 00110: the data is only in 3A. Code 11111: temporary data fault.
- One group type carries one AID.

### 4A: clock time

| Field | Position |
| --- | --- |
| Modified Julian Day (17 bits) | Block 2 bits 1–0, then block 3 bits 15–1 |
| Hour, UTC (5 bits) | Block 3 bit 0, then block 4 bits 15–12 |
| Minute (6 bits) | Block 4 bits 11–6 |
| Sign of the local offset, 1 = negative | Block 4 bit 5 |
| Local offset in half hours (5 bits) | Block 4 bits 4–0 |

When the day is 0, the receiver does not update the date. If the network sends TMC, an accurate CT is necessary.

### 10A: programme type name

Block 2: bit 4 is the A/B flag, bits 3–1 are 0, and bit 0 is the segment. Blocks 3 and 4 have four characters. The name has 8 characters.

### 14A and 14B: enhanced other networks

14A block 2: bit 4 is TP of the other network, and bits 3–0 are the variant. Block 4 is the PI of the other network.

| Variant | Block 3 |
| --- | --- |
| 0 to 3 | Two PS characters of the other network |
| 4 | AF codes, method A |
| 5 to 8 | Mapped FM pair: tuned frequency, other frequency |
| 9 | Mapped pair: tuned FM frequency, AM frequency |
| 10 | Mapped pair, where the other frequency is in the second FM band |
| 11 | Reserved |
| 12 | Linkage information |
| 13 | Bits 15–11 PTY, bit 0 TA of the other network |
| 14 | Reserved (formerly PIN) |
| 15 | For the broadcaster only |

14B block 2: bit 4 is TP and bit 3 is TA of the other network. Bits 2–0 are reserved. Block 4 is the PI of the other network.

### 15A: long PS

Block 2: bit 4 is TA, bit 3 is reserved, and bits 2–0 are the segment. Blocks 3 and 4 have 4 bytes. The name has 32 bytes of UTF-8 maximum and is static. End a shorter name with 0x0D.

### 15B: fast tuning

Block 4 repeats the content of block 2. Bit 4 is TA, bit 3 is reserved, bit 2 is DI and bits 1–0 are the segment. Send up to approximately 8 groups after each change of TA.

## Rules for the features (part 2, clauses 5 and 7)

### PI and ECC

| Nibble | Meaning |
| --- | --- |
| 1 | Country identifier (CI), 1 to F; 0 is not permitted |
| 2 | Area: 0 local, 1 international, 2 national, 3 supra-regional, 4 to F regional 1 to 12 |
| 3 and 4 | Programme reference, 01 to FF |

- A PI is unique for one programme in an area. The ECC and the CI together identify the country.
- A short-range transmitter uses reference 00, and nibble 2 is 1 if it sends an AF list, or 0 if it does not (P2 7.1.6).

### TP and TA (P2 T8)

| TP | TA | Meaning |
| --- | --- | --- |
| 0 | 0 | No traffic announcements, here or through EON |
| 0 | 1 | EON gives information about a different programme with traffic announcements |
| 1 | 0 | This programme carries traffic announcements; none now. It can also use EON |
| 1 | 1 | A traffic announcement is on air now |

PTY 22 (Travel) is not for road traffic problems. Use TP and TA.

### PS, long PS and PTYN

PS and long PS are static names. Do not use PS, long PS or PTYN to send sequential text. If long PS is sent, the receiver shows it and not PS (P5 T1).

### Alternative frequencies (P2 7.5)

| Code | Meaning |
| --- | --- |
| 0 | Not used |
| 1 to 204 | 87.6 to 107.9 MHz: 87.5 + 0.1 × n |
| 205 | Filler |
| 206 to 223 | Not assigned |
| 224 | No AF |
| 225 to 249 | 1 to 25 AF codes follow |
| 250 | One LF or MF frequency follows |
| 251 to 255 | Not assigned |

| LF and MF code | Region | Frequency (kHz) |
| --- | --- | --- |
| 1 to 15 | 1 and 3 | 153 to 279: 144 + 9 × n |
| 16 to 135 | 1 and 3 | 531 to 1602: 531 + 9 × (n − 16) |
| 16 to 133 | 2 (Brazil) | 530 to 1700: 530 + 10 × (n − 16) |

**64.1 to 88.0 MHz:** ODA 0x6365 uses 9-bit codes 257 to 496: 64.0 + 0.1 × (n − 256). EON mapped codes for this band use the code minus 256.

- **Method A:** a list of 25 frequencies maximum, sent in pairs. The first pair has the count.
- **Method B:** the first pair has the count and the tuned frequency. Each next pair has the tuned frequency and one alternative.
- In method B, an ascending pair is the same programme. A descending pair is a regional variant.
- Divide method B lists that have more than 12 frequencies.
- A receiver finds method B because the tuned frequency occurs again in the pairs.
- The PI codes of regional variants differ only in nibble 2.

### Enhanced other networks (P2 7.6)

1. When a traffic announcement starts on a different network, send 14B up to 8 times (4 minimum), at 4 groups/s or more.
2. Keep 2 s or more between references to two different networks.
3. The receiver changes network only on 14B with TA = 1. It returns when TA becomes 0 in 0A or 15B.
4. When the PTY of another network changes, send 14A variant 13 four to eight times in 4 s maximum.
5. Do not mix AF methods for one service.

### Linkage (P2 Annex A)

14A variant 12, block 3:

| Bit | 15 | 14 | 13 | 12 | 11–0 |
| --- | --- | --- | --- | --- | --- |
| Content | LA | EG, extended generic | Not used | ILS, international link | LSN, linkage set number |

If ILS is 1, bits 11–8 are the country identifier and bits 7–0 are the link number. LSN 0 is not linked. LA is 1 for an active link and 0 for a future link.

### Date conversion (P2 Annex B)

Valid from 1 March 1900 to 28 February 2100. MJD 45218 is Monday, 6 September 1982.

```
MJD to date (Y counts from 1900, int removes the decimals)
  Y1 = int((MJD - 15078.2) / 365.25)
  M1 = int((MJD - 14956.1 - int(Y1 * 365.25)) / 30.6001)
  D  = MJD - 14956 - int(Y1 * 365.25) - int(M1 * 30.6001)
  K  = 1 if M1 is 14 or 15, else 0
  Y  = Y1 + K
  M  = M1 - 1 - 12 * K

Date to MJD
  L   = 1 if M is 1 or 2, else 0
  MJD = 14956 + D + int((Y - L) * 365.25) + int((M + 1 + 12 * L) * 30.6001)

Day of the week (1 = Monday)
  WD = ((MJD + 2) mod 7) + 1
```

## Repetition rates (part 2, clause 8)

The tables are examples and not limits. The values are groups each minute on stream 0, from a total of approximately 685.

| Group | T15 basic | T16 network | T17 with TMC | T18 with UTF-8 | T19 network and TMC |
| --- | --- | --- | --- | --- | --- |
| 0A | 270 | 240 | 240 | 60 | 180 |
| 1A | 12 | 12 | 12 | 12 | 12 |
| 2A | 402 | 192 | 192 | – | 128 |
| 3A | – | – | 12 | 12 | 12 |
| 4A | 1 | 1 | 1 | 1 | 1 |
| 8A | – | – | 171 | – | 114 |
| 14A | – | 240 | – | – | 238 |
| 15A | – | – | – | 342 | – |
| ODA or spare | – | – | 57 | 270 | – |

The time to send a 64-character text two times is approximately 5 s at 402, 10 s at 192 and 15 s at 128 groups each minute. Emergency warnings can use up to 75 % of the capacity.

ITU-R BS.643-4 (T3) gives these rates for each second: PI, PTY and TP 11.4; PS 1; AF 4; TA 4; DI 1; M/S 4; RT 0.2; EON up to 2. Two 0A groups each second are the minimum for PS and AF. IEC 62106-2 no longer uses M/S, and only the PTYI bit of DI.

## RDS2: type C groups and file transfer (part 2)

The upper streams carry only type C groups. The high byte of block 1 is the function header: FID (bits 15–14) and FN (bits 13–8) (P2 T1).

| FID | FN | Meaning |
| --- | --- | --- |
| 00 | 000000 | Tunnelled A or B group. Block 1 is 0x0000; the PI is that of stream 0 |
| 00 | 10yyyy | File data (RFT) on pipe yyyy, 0 to 15 |
| 01 | cccccc | ODA data on channel 0 to 63; 0 to 15 are for ODAs with files |
| 10 | 000000 | AID assignment |
| 11 | Any | Reserved |

**Assignment groups (P2 4.4.3).** The low byte of block 1 has the method (bits 7–6) and the first channel (bits 5–0). Methods 2 to 4 use successive channels.

| Method | Block 2 | Block 3 | Block 4 |
| --- | --- | --- | --- |
| 1 (code 00) | AID | Data | Data |
| 2 (code 01) | AID 1 | Data 1 | AID 2 |
| 3 (code 10) | AID 1 | AID 2 | Data 2 |
| 4 (code 11) | AID 1 | AID 2 | AID 3 |

The assignment is in the same stream as the ODA. Channel numbers are common to streams 1 to 3.

### File transfer, RFT (P2 Annex C)

RFT uses method 1, and the channel number is the pipe number. Bits 15–12 of block 3 are the variant.

- **Variant 0 (necessary):** block 3 bit 11 is the CRC flag, bits 10–8 the file version and bits 7–2 the file ID. Block 3 bits 1–0 and block 4 are the file size (18 bits).
- **Variant 1:** block 3 bits 11–9 are the CRC mode and bits 8–0 the chunk address. Block 4 is the CRC-16.
- **Variants 2 to 7** are about the file. **Variants 8 to 15** are not.

| CRC mode | Chunk (groups of 5 bytes) | Largest file (bytes) | Largest chunk address |
| --- | --- | --- | --- |
| 0 | Full file | 163 840 | – |
| 1 | 16 | 40 960 | 511 |
| 2 | 32 | 81 920 | 511 |
| 3 | 64 | 163 840 | 511 |
| 4 | 128 | 163 840 | 255 |
| 5 | 256 | 163 840 | 127 |
| 6 | Reserved | – | – |
| 7 | Automatic, 1 to 3 | 163 840 | 511 |

**Data group:** the low byte of block 1 has the toggle bit (bit 7). The next 15 bits are the segment address: 7 bits in block 1 and 8 bits in the high byte of block 2. The other 5 bytes are file data. Fill the last segment with zeros.

### CRC-16 (P2 Annex D)

Polynomial 0x1021, initial value 0xFFFF, most significant bit first, inverted result. RFT, NFM and UECP use it. Our implementation gives 0x9723 for the example in the annex.

## Open Data Applications (parts 3 and 6)

Each application has a registered 16-bit AID. The RDS Forum registers AIDs, and the NRSC does this in the USA. AIDs 0xFFC0 to 0xFFFF are for tests and are not permitted in commercial receivers. An ODA must not change the primary RDS features (P3).

| AID | Application | Carrier | Source |
| --- | --- | --- | --- |
| 0xCD46 | TMC | 8A | P6 4.1.1 |
| 0x4BD7 | RT+ for RadioText | A or B streams | P6 Annex A |
| 0x4BD8 | RT+ for eRT | A or B streams | P6 Annex A |
| 0x6552 | Enhanced RadioText (eRT) | Version A groups | P6 Annex C |
| 0x6365 | AF list from 64.1 to 107.9 MHz | Version A groups | P6 Annex D |
| 0xFF7F | Station logo | Type C, RFT | P6 Annex E |
| 0xFF80 | Slideshow | Type C, RFT | P6 Annex F |
| 0xFF70 | Internet connection | Type C | P6 Annex G |

### RadioText Plus (P6 Annex A)

RT+ marks parts of the RadioText, for example the title and the artist. Each group has two tags.

**3A block 3:** bits 15–13 are 0, bit 12 is the control bit (CB), bits 11–8 are the server control bits (SCB) and bits 7–0 the template number.

| Field of the RT+ group | Position |
| --- | --- |
| Item toggle | Block 2 bit 4 |
| Item running | Block 2 bit 3 |
| Tag 1 class (6 bits) | Block 2 bits 2–0, block 3 bits 15–13 |
| Tag 1 start (6 bits) | Block 3 bits 12–7 |
| Tag 1 length (6 bits) | Block 3 bits 6–1 |
| Tag 2 class (6 bits) | Block 3 bit 0, block 4 bits 15–11 |
| Tag 2 start (6 bits) | Block 4 bits 10–5 |
| Tag 2 length (5 bits) | Block 4 bits 4–0 |

- The length is the number of characters after the first one. Thus, length 0 is one character.
- Send 3A at least each 10 s, and the RT+ group at least each 2 s.
- Use tag 1 for text of more than 32 characters. Tags must not overlap.
- An unused tag has class 0. To clear a class, point its tag at a space.
- When you clear one Item class, clear all Item classes.

Test example: “You are listening to ‘House of the rising sun’ by Eric Burdon” gives title start 22, length 22, and artist start 50, length 10.

**RT+ classes (P6 TA.2):**

| Codes | Classes in sequence |
| --- | --- |
| 0 | DUMMY\_CLASS |
| 1–6 | ITEM.TITLE, ITEM.ALBUM, ITEM.TRACKNUMBER, ITEM.ARTIST, ITEM.COMPOSITION, ITEM.MOVEMENT |
| 7–11 | ITEM.CONDUCTOR, ITEM.COMPOSER, ITEM.BAND, ITEM.COMMENT, ITEM.GENRE |
| 12–17 | INFO.NEWS, INFO.NEWS.LOCAL, INFO.STOCKMARKET, INFO.SPORT, INFO.LOTTERY, INFO.HOROSCOPE |
| 18–23 | INFO.DAILY\_DIVERSION, INFO.HEALTH, INFO.EVENT, INFO.SCENE, INFO.CINEMA, INFO.TV |
| 24–30 | INFO.DATE\_TIME, INFO.WEATHER, INFO.TRAFFIC, INFO.ALARM, INFO.ADVERTISEMENT, INFO.URL, INFO.OTHER |
| 31–35 | STATIONNAME.SHORT, STATIONNAME.LONG, PROGRAMME.NOW, PROGRAMME.NEXT, PROGRAMME.PART |
| 36–40 | PROGRAMME.HOST, PROGRAMME.EDITORIAL\_STAFF, PROGRAMME.FREQUENCY, PROGRAMME.HOMEPAGE, PROGRAMME.SUBCHANNEL |
| 41–45 | PHONE.HOTLINE, PHONE.STUDIO, PHONE.OTHER, SMS.STUDIO, SMS.OTHER |
| 46–49 | EMAIL.HOTLINE, EMAIL.STUDIO, EMAIL.OTHER, MMS.OTHER |
| 50–53 | CHAT, CHAT.CENTRE, VOTE.QUESTION, VOTE.CENTRE |
| 54–55 | Reserved |
| 56–58 | Private classes |
| 59–63 | PLACE, APPOINTMENT, IDENTIFIER, PURCHASE, GET\_DATA |

### Enhanced RadioText (P6 Annex C)

- 128 bytes maximum, in 32 segments of 4 bytes. Block 2 bits 4–0 are the segment address.
- 3A block 3: bit 0 is 1 for UTF-8 and 0 for UCS-2 (stream 0 only). The other bits are 0.
- Fill the end with 0x0D. Send 4 groups/s or more, and each text three times or more.
- Send 3A at least each 10 s.
- With RT+, use 64 characters or less. Do not send RT and eRT together on stream 0.

### AF list ODA (P6 Annex D)

Each group has four 9-bit AF codes. Block 2 bits 3–0 are the top bits of codes 1 to 4, and blocks 3 and 4 are the low bytes. Send the group at least each 10 s. Also keep the frequencies above 87.5 MHz in 0A.

### Station logo (P6 Annex E)

PNG is preferred, and JPEG is permitted. Use the CRC. The receiver stores the logo with the PI.

| File ID | Aspect ratio | Size |
| --- | --- | --- |
| 0 | 1:1 | 3000 bytes maximum |
| 1 | 4:3 | 3000 bytes maximum |
| 2 | 1:1 | More than 3000 bytes |
| 3 | 4:3 | More than 3000 bytes |

### Slideshow (P6 Annex F)

- Pictures are 240 × 240 or 320 × 240 pixels, and 16 000 bytes maximum. The time to receive one is 90 s maximum.
- There are 16 slides. For slide S, the file IDs are 4S (image), 4S + 1 (preview), 4S + 2 (content) and 4S + 3 (URLs).
- A directory group on the ODA channel tells the receiver which slide to show. Send it at least each 5 s.

| Part of the directory group | Bits |
| --- | --- |
| Block 1 low byte | 7 M, 6 T, 5–4 reserved, 3 image flag, 2–0 image version |
| Block 2 | 15 preview flag, 14–12 version; 11 content flag, 10–8 version; 7 URL flag, 6–4 version; 3–0 slide |
| Blocks 3 and 4 (next two slides) | 15–14 reserved, 13 image flag, 12–10 version, 9 P, 8 C, 7 U, 6–4 common version, 3–0 slide |

### Internet connection (P6 Annex G)

The low byte of block 1 has the address type (bits 7–5) and the link ID (bits 4–0).

| Address type | Content |
| --- | --- |
| 0xx | Text (URL) in segments; 760 bytes maximum |
| 100 | IPv4: address in blocks 2 and 3, port in block 4 |
| 101, 110, 111 | IPv6, parts 0, 1 and 2 |

Link ID: 0 same audio as a stream, 1 RDS data stream (NFM), 2 slideshow image, 3 slide, 4 logo.

### RDS without FM: NFM (P6 Annex H)

NFM sends RDS groups on other bearers, such as IP. An 8-byte header comes first, then type C groups of 8 bytes without checkwords. A and B groups are tunnelled. If the PI or the ECC is not known, its field is zero.

| Header field | Bits |
| --- | --- |
| Number of groups, header included | 16 |
| CRC-16 of the data | 16 |
| PI | 16 |
| ECC | 8 |
| Reserved | 8 |

## Country codes: ECC and CI (P4 T1 to T3)

The codes in the cells are the CI (nibble 1 of the PI), then the ISO country code. We made the table from the text of part 4 and examined the irregular rows by eye.

| ECC | CI and country |
| --- | --- |
| A0 | 1–9, A, B, D, E: US, PR, VI |
| A1 | B, C, D, E: CA; F GL |
| A2 | 1 AI, 2 AG, 3 EC, 4 FK, 5 BB, 6 BZ, 7 KY, 8 CR, 9 CU, A AR, **B, C, D, 3 BR**, C BM, D AN, E GP, F BS |
| A3 | 1 BO, 2 CO, 3 JM, 4 MQ, 6 PY, 7 NI, 9 PA, A DM, B DO, C CL, D GD, E Turks and Caicos, F GY |
| A4 | 1 GT, 2 HN, 3 AW, 5 MS, 6 TT, 7 PE, 8 SR, 9 UY, A KN, B LC, C El Salvador, D HT, E VE, F VG |
| A5 | B, D, E, F: MX; C VC |
| A6 | F PM |
| D0 | 1 CM, 2 CF, 3 DJ, 4 MG, 5 ML, 6 AO, 7 GQ, 8 GA, 9 GN, A ZA, B BF, C CG, D TG, E BJ, F MW |
| D1 | 1 NA, 2 LR, 3 GH, 4 MR, 5 ST, 6 CV, 7 SN, 8 GM, 9 BI, A Ascension, B BW, C KM, D TZ, E ET, F NG |
| D2 | 1 SL, 2 ZW, 3 MZ, 4 UG, 5 SZ, 6 KE, 7 SO, 8 NE, 9 TD, A GW, B CD, C CI, E ZM, F ER |
| D3 | 3 EH, 4 Cabinda, 5 RW, 6 LS, 8 SC, A MU, C SD |
| D4 | A SS |
| E0 | 2 DZ, 3 AD, 4 IL, 5 IT, 6 BE, 7 RU, 8 PS, 9 AL, A AT, B HU, C MT, D DE, F EG |
| E1 | 1 GR, 2 CY, 3 SM, 4 CH, 5 JO, 6 FI, 7 LU, 8 BG, 9 DK, A GI, B IQ, C GB, D LY, E RO, F FR |
| E2 | 1 MA, 2 CZ, 3 PL, 4 VA, 5 SK, 6 SY, 7 TN, 9 LI, A IS, B MC, C LT, D RS, E ES, F NO |
| E3 | 1 ME, 2 IE, 3 TR, 5 TJ, 8 NL, 9 LV, A LB, B AZ, C HR, D KZ, E SE, F BY |
| E4 | 1 MD, 2 EE, 3 MK, 6 UA, 7 Kosovo, 8 PT, 9 SI, A AM, B UZ, C GE, E TM, F BA |
| E5 | 3 KG |
| F0 | 1–8 AU (by state), 9 SA, A AF, B MM, C CN, D KP, E Bahrain, F MY |
| F1 | 1 KI, 2 BT, 3 BD, 4 PK, 5 FJ, 6 OM, 7 NR, 8 IR, 9 NZ, A SB, B BN, C LK, D TW, E KR, F HK |
| F2 | 1 KW, 2 QA, 3 KH, 4 WS, 5 IN, 6 MO, 7 VN, 8 PH, 9 JP, A SG, B MV, C ID, D AE, E NP, F VU |
| F3 | 1 LA, 2 TH, 3 TO, 8 CN, 9 PG, B YE, E FM, F MN |
| F4 | 9 CN, B MH |

Australia: 1 Capital Territory, 2 New South Wales, 3 Victoria, 4 Queensland, 5 South Australia, 6 Western Australia, 7 Tasmania, 8 Northern Territory.

## Character sets (P4 5.2)

PS, PTYN and RT use the basic RDS set. Long PS and eRT use UTF-8.

Codes 0x20 to 0x7E are ASCII, with these exceptions:

| Code | RDS character | ASCII character |
| --- | --- | --- |
| 0x24 | ¤ | $ |
| 0x5E | ― | ^ |
| 0x60 | ‖ | \` |
| 0x7E | ¯ | \~ |

0x7F and 0xFF are not assigned. The control codes in use are 0x0A and 0x0D. The table gives codes 0x80 to 0xFE, 16 characters in each row.

```
      0 1 2 3 4 5 6 7 8 9 A B C D E F
0x8_  á à é è í ì ó ò ú ù Ñ Ç Ş ß ¡ Ĳ
0x9_  â ä ê ë î ï ô ö û ü ñ ç ş ğ ı ĳ
0xA_  ª α © ‰ Ğ ě ň ő π € £ $ ← ↑ → ↓
0xB_  º ¹ ² ³ ± İ ń ű µ ¿ ÷ ° ¼ ½ ¾ §
0xC_  Á À É È Í Ì Ó Ò Ú Ù Ř Č Š Ž Đ Ŀ
0xD_  Â Ä Ê Ë Î Ï Ô Ö Û Ü ř č š ž đ ŀ
0xE_  Ã Å Æ Œ ŷ Ý Õ Ø Þ Ŋ Ŕ Ć Ś Ź Ŧ ð
0xF_  ã å æ œ ŵ ý õ ø þ ŋ ŕ ć ś ź ŧ
```

All characters of Portuguese are in this set.

## Programme types (P4 T7 and TA.15, P9 TB.1)

The English names are the recommended displays of 8 and 16 characters. The Portuguese names are the terms in P4 TA.15, which is European Portuguese.

| PTY | RDS, 8 characters | RDS, 16 characters | Portuguese (IEC) | RBDS |
| --- | --- | --- | --- | --- |
| 0 | (blank) | (blank) | Não definido | (blank) |
| 1 | News | News | Notícias | News |
| 2 | Affairs | Current affairs | Actualidade | Information |
| 3 | Info | Information | Informação | Sports |
| 4 | Sport | Sport | Desporto | Talk |
| 5 | Educate | Education | Educação | Rock |
| 6 | Drama | Drama | Teatro Radiofónico | Classic Rock |
| 7 | Culture | Cultures | Cultura | Adult Hits |
| 8 | Science | Science | Ciência | Soft Rock |
| 9 | Varied | Varied speech | Variado | Top 40 |
| 10 | Pop M | Pop music | Música Pop | Country |
| 11 | Rock M | Rock music | Música Rock | Oldies |
| 12 | Easy M | Easy listening | Música Ligeira | Soft |
| 13 | Light M | Light classics m | Clássica Ligeira | Nostalgia |
| 14 | Classics | Serious classics | Música Clássica | Jazz |
| 15 | Other M | Other music | Outras Músicas | Classical |
| 16 | Weather | Weather & metr | Meteorologia | Rhythm and Blues |
| 17 | Finance | Finance | Economia | Soft R & B |
| 18 | Children | Children’s progs | Programa Infantil | Foreign Language |
| 19 | Social | Social affairs | Acontec Sociais | Religious Music |
| 20 | Religion | Religion | Religião | Religious Talk |
| 21 | Phone in | Phone in | Telefonemas dos ouvintes | Personality |
| 22 | Travel | Travel & touring | Viagens | Public |
| 23 | Leisure | Leisure & hobby | Lazer | College |
| 24 | Jazz | Jazz music | Música de Jazz | Hablar Espanol |
| 25 | Country | Country music | Música Country | Musica Espanol |
| 26 | Nation M | National music | Música Nacional | Hip-Hop |
| 27 | Oldies | Oldies music | Música Antiga | Not assigned |
| 28 | Folk M | Folk music | Música Folk | Not assigned |
| 29 | Document | Documentary | Documentário | Weather |
| 30 | TEST | Alarm test | Teste de Alarme | Emergency Test |
| 31 | Alarm ! | Alarm – Alarm ! | Alarme | ALERT! ALERT! |

Part 4 Annex A also has names of 8 and 16 characters in Portuguese and in other languages. Do not use codes 30 and 31 for a search.

## Receiver profiles (part 5)

The mark “RDS” is for receivers that decode stream 0. The mark “RDS2” is for receivers that also decode streams 1 to 3, tunnelled groups and type C groups. RDS2 receivers also need a data interface for updates. The manufacturer usually certifies the receiver. A compliance test uses IEC 62634.

M is mandatory, R is recommended and O is optional.

| Feature | Hi-Fi | Portable | Smartphone | Car radio |
| --- | --- | --- | --- | --- |
| PI | M | M | M | M |
| AF | R | R | O | M |
| CT | R | R | O | M |
| ECC with PI | R | R | R | R |
| PS | M | R | M | M |
| Long PS | R | R | R | R |
| PTY selection | R | R | R | R |
| PTY 31 (alarm) | R | R | R | M |
| RadioText | R | R | R | R |
| RT+ | O | O | R | R |
| eRT | O | O | O | O |
| TP and TA | R | R | O | M |
| EON TP | R | R | O | M |
| EON TA | O | R | O | M |
| Regional programmes | R | R | R | M |

If a country does not use a feature, M can change to O.

## RBDS: North America (part 9)

RBDS uses the same modulation, groups and features as RDS. There are three differences: PI, PTY and PS. The PS can be dynamic, with no limit on content or rate (P9 4.2.3).

**PI from the call letters.** A = 0 to Z = 25. L1, L2 and L3 are the three letters after K or W.

```
VAL = L1 * 676 + L2 * 26 + L3
K stations: PI = VAL +  4096    (KAAA 0x1000 to KZZZ 0x54A7)
W stations: PI = VAL + 21672    (WAAA 0x54A8 to WZZZ 0x994F)

If nibble 2 is 0:         p0qr becomes Apqr   (0x1045 -> 0xA145)
If the last byte is 00:   pq00 becomes AFpq   (0x1C00 -> 0xAF1C)
```

Test vectors: KGTB is 0x21C7 and WKTI is 0x7106.

| PI range | Use |
| --- | --- |
| 0x0000 to 0x0FFF | Reserved |
| 0x9950 to 0x9EFF | Stations with three call letters (P9 TA.4) |
| B\_01 to B\_FF, E\_01 to E\_FF | Linked networks; nibble 2 is the area code |
| D\_01 to D\_FF | AM and HD multicast on FM translators |
| C\_\_\_ | Canada (some CBC stations use B\_02 to B\_05) |
| F\_\_\_ | Mexico |

- Only the B and E ranges use area codes in nibble 2.
- With TMC, a station can put 1 in nibble 1. Thus, the PI does not always give the call letters.
- A translator that repeats an FM station uses the PI of that station.

## UECP: encoder protocol (part 10)

overseer needs UECP only if it sends data to an encoder or reads the data from a studio link.

### Frame (P10 8.2)

| Field | Length | Content |
| --- | --- | --- |
| STA | 1 byte | 0xFE |
| ADD | 2 bytes | Site address (10 bits), encoder address (6 bits) |
| SQC | 1 byte | Sequence counter 1 to 255; 0 = not used |
| MFL | 1 byte | Message length before byte stuffing |
| MSG | 0 to 255 bytes | One or more message elements |
| CRC | 2 bytes | CRC-16 from ADD to the end of MSG |
| STP | 1 byte | 0xFF |

**Byte stuffing** between STA and STP: 0xFD becomes FD 00, 0xFE becomes FD 01 and 0xFF becomes FD 02. Calculate the CRC before the byte stuffing.

**Message element:** MEC, then DSN, PSN, MEL and MED if the command uses them.

- DSN is the data set: 0 current, 1 to 253 specific, 254 all but the current one, 255 all.
- PSN is the programme service: 0 is the main service.
- MEL is the data length and MED is the data.

Test vector, with a CRC that we calculated and is correct:

```
FE D1 52 01 0B 02 03 06 20 50 53 20 52 44 53 20 25 F4 FF
PS " PS RDS ", site 0x345, encoder 0x12, data set 3, service 6
```

### Rules for encoders

- 4A, 14B and 15B are not in the group sequence. The encoder adds them automatically, and 4A has the highest priority (P10 8.5.5).
- The encoder adds the assignment groups of streams 1 to 3 automatically.
- An encoder must let the user set the reserved bits (P10 8.3.4).
- On IP, one packet carries one UECP frame, by UDP or TCP. Use ports 49152 to 65535 (P10 Annex B).
- For RFT, use alternative 1 (MEC 50, 57, 58) or alternative 2 (MEC 51, 55). Do not mix them.

### Message element codes (P10 Annex E)

| MEC | Function | MEC | Function |
| --- | --- | --- | --- |
| 01 | PI | 2D | Command of a manufacturer |
| 02 | PS | 2E | Linkage |
| 03 | TP and TA | 30 | TMC (old) |
| 04 | DI and PTYI | 38 | Extended group sequence, stream 0 |
| 07 | PTY | 3A | Encoder access right |
| 09 | Clock correction | 3B, 3C, 3D | Port mode, speed, time-out |
| 0A | RT | 3E | PTYN |
| 0B | PSN on or off | 3F | EON on or off |
| 0D | Clock setting | 40 | ODA configuration, 3A data |
| 0E | RDS level, 0 to 8191 mV p-p | 41 | ODA group sequence |
| 13 | AF | 42 | ODA data (old) |
| 14 | EON AF | 43 | ODA priority |
| 15 | EON TA control | 44 | ODA repetition and burst |
| 16 | Group sequence, stream 0 | 45 | ODA spinning wheel |
| 17 | Request message | 46 | ODA data |
| 18 | Acknowledgement | 47 | ODA access right |
| 19 | CT on or off | 48, AA | DAB label command, message |
| 1A | ECC and slow labelling | 50, 51 | Type C channel assignment |
| 1C | Select data set | 53 | Type C priority |
| 1D | Select reference input | 54 | Type C burst |
| 1E | RDS on or off | 55, 57 | RFT file data |
| 21 | Long PS | 56 | Type C ODA data |
| 22 | RDS phase, 0.1° steps | 58 | RFT variants 2 to 7 |
| 23, 27 | Site address, encoder address | 59 | RFT file sequence |
| 24 | Free-format group | 61 | Type C group sequence |
| 26 | Transparent data (old) | 83 | Type C extended sequence |
| 28 | PSN list | E0 | Level of streams 1 to 3 |
| 29 | Variant sequence | E1 | Streams 1 to 3 on or off |
| 2A | TA control |  |  |
| 2B | EWS (old) |  |  |
| 2C | Communication mode |  |  |

This document does not give the data bytes of each command. They are in P10 Annex A, and Annex G has the old commands.

### Acknowledgement codes (MEC 18)

| Code | Meaning | Code | Meaning |
| --- | --- | --- | --- |
| 0 | Correct | 8 | Incorrect field length |
| 1 | CRC error | 9 | Message not acceptable |
| 2 | Message not received | 10 | No end byte |
| 3 | Unknown message | 11 | Buffer overflow |
| 4 | DSN error | 12 | Incorrect byte stuffing |
| 5 | PSN error | 13 | End byte too early |
| 6 | Parameter out of range | 14 | Correct, but not interpreted |
| 7 | Incorrect element length | 15 | RFT frame missing |

## Errors and conflicts in the standard

We found these items when we compared the parts and calculated the examples. The last column is our recommendation for overseer.

| Where | Problem | Recommendation |
| --- | --- | --- |
| P2 and P4 | They name part 7 for North America | Use part 9 |
| P2 4.1 and P10 against P6 | AID each 5 s, but 10 s for RT+ and eRT | Report more than 5 s as a warning for general ODAs, and 10 s for RT+ and eRT |
| P2 C.1.3 | Text gives 81 960 bytes, the table gives 81 920 | Use 81 920 (32 × 5 × 512) |
| P2 T13 and P6 | Region 2 MF codes stop at 1700 kHz in P2 and 1610 kHz in P6 | Accept to 1700 kHz |
| P4 T4 and T5 | Code 0xCE is Đ in one table and Ð in the other | The glyphs look the same; use U+0110, the partner of đ (0xDE) |
| P4 T5 and T6 | Code 0x60 has two different Unicode values | Use U+2016 |
| P6 G.4.2 | Port range is “0x00 to 0xFF” | Use 16 bits, 0x0000 to 0xFFFF |
| P9 A.2.1 | WYAY and WYAI are 0x4F78 and 0x4F68, but the formula gives 0x9420 and 0x9410 | Use the formula |
| P9 A.2.2 | The WKTI example prints I = 9 | I is 8; the total is correct |
| P10 A.2.8 | The second RT example says “add, 8 times”, but its byte means “flush, 2 times” | Use the bit table |
| P10 A.5.2 | The text of the MEC 22 example says input 4, but its byte means entry 2 | Use the bit table |

## Edition check

Project rule: always use the latest edition. We did this check on 2026-12-31. IEC pages do not show a status word. Thus, “no newer edition” means that the page of the document shows none. The project owner also checked the IEC 62106 files by hand on the same date and confirmed that they are current.

| Document | Latest edition | Result |
| --- | --- | --- |
| IEC 62106-1 | 2018, ed. 1 | No newer edition |
| [IEC 62106-2](https://webstore.iec.ch/en/publication/66725) | 2021, ed. 2 | No newer edition |
| [IEC 62106-3](https://webstore.iec.ch/en/publication/60310) | 2018, ed. 1 | No newer edition |
| IEC 62106-4 | 2018, ed. 1 | No newer edition |
| [IEC 62106-5](https://webstore.iec.ch/publication/60313) | 2018, ed. 1 | No newer edition |
| [IEC 62106-6](https://webstore.iec.ch/en/publication/77593) | 2023, ed. 2 | No newer edition |
| [IEC 62106-9](https://webstore.iec.ch/en/publication/66425) | 2021, ed. 1 | No newer edition |
| [IEC 62106-10](https://webstore.iec.ch/publication/66426) | 2021, ed. 1 | No newer edition |
| [ITU-R BS.643](https://www.itu.int/rec/R-REC-BS.643/en) | BS.643-4, 12/2022 | In force |
| [IEC 62634](https://webstore.iec.ch/publication/22023) | 2015, ed. 2 | No newer edition; we do not have it |
| [ISO 14819-1](https://www.iso.org/standard/76781.html) | 2021, ed. 3 | Confirmed in 2026; we do not have it |
| [ISO 14819-2](https://www.iso.org/standard/76782.html) | 2021, ed. 3, with Amendment 1:2026 | Confirmed in 2026; we do not have it |
| Anatel Ato 8104 | 2022, changed by [Ato 17277/2023](https://informacoes.anatel.gov.br/legislacao/atos-de-requisitos-tecnicos-de-gestao-do-espectro/2023/1907-ato-17277) | The change is only about fees. We found no replacement, but we cannot confirm that there are no other changes |

## Sources

- IEC 62106 parts 1 to 6, 9 and 10: [RDS-Spec repository](https://github.com/Anthony96922/RDS-Spec). The repository shows a public domain licence, but the PDF files have an IEC copyright.
- [RDS Forum, RDS specification page](https://www.rds.org.uk/pages/rds-specification.html): list of parts and the draft.
- [ITU-R BS.643-4 (12/2022)](https://www.itu.int/dms_pubrec/itu-r/rec/bs/R-REC-BS.643-4-202212-I!!PDF-E.pdf): levels, decoder range and rates. ITU has the copyright.
- [Anatel Ato 8104/2022](https://informacoes.anatel.gov.br/legislacao/atos-de-requisitos-tecnicos-de-gestao-do-espectro/2022/1687-ato-8104): the Brazilian rule.
