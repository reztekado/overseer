# FM limits

`crates/overseer-rules` compares the [FM measurements](fm-modulation.md) with the limits of the ITU and of Anatel, the Brazilian agency. The two results are separate, because a station can agree with one and not with the other.

## Results

| `Verdict` | Meaning |
|---|---|
| `Inside` | All the possible values are in the limit |
| `NotSure` | The measurement cannot give an answer |
| `Outside` | All the possible values are out of the limit |

Each value has an uncertainty, which is an `Interval`. A value near a limit is thus `NotSure`. Use `Interval::UNKNOWN` for a value that is not available or not reliable.

## Limits in the code

| Measurement | ITU | Anatel, Ato nº 8104/2022, Anexo I |
|---|---|---|
| Carrier | ±2000 Hz, or ±3000 Hz up to 50 W (SM.1045-1, Table 1) | ±2000 Hz (1.1.2) |
| Deviation | 75 kHz: not more than 0.000001 of the samples above 77 kHz, in 15 minutes or more (SM.1268-5, Annex 2) | Frequent peaks up to 75 kHz (2.2), or up to 82.5 kHz for stereo with a secondary channel (1.1.8 e) |
| MPX power | 0 dBr in each 60 s (BS.412-9, 2.5.1) | No limit |
| Pilot deviation | 8 % to 10 % of 75 kHz: 6.0 to 7.5 kHz (BS.450-4, 2.2.2.4) | The same (1.1.7 b) |
| Pilot frequency | 19 000 Hz ±2 Hz, one half of 38 kHz ±4 Hz (BS.450-4, 2.2.2) | 19 000 Hz ±2 Hz (1.1.7 b) |
| Secondary channels with RDS, sum of the levels | No limit in the code | 20 % (15 kHz) in stereo, 30 % (22.5 kHz) in mono (1.1.8 c) |
| Secondary channels above 75 kHz, sum of the levels | No limit in the code | 10 % (7.5 kHz) (1.1.8 d) |

The program does not know the power of the station. For the ITU, a carrier error between 2000 Hz and 3000 Hz is thus `NotSure`.

### The deviation limit of Anatel

- A peak is frequent if it occurs more than 15 times in one minute. Anatel permits rare peaks above the limit.
- The limit of 110 % (82.5 kHz) applies only if the station has stereo and a secondary channel from 53 to 99 kHz, for example RDS. The ITU has no such exception.
- overseer [finds RDS](rds.md). It also finds [other signals](secondary-channels.md), but distortion can cause them. For a stereo station without RDS, a value between 75 kHz and 82.5 kHz is thus `NotSure`.
- The act gives no method and no minimum time. The result is for the time of the measurement only.

### The secondary channels

- The sum contains RDS and all the signals that overseer [finds from 60 to 99 kHz](secondary-channels.md).
- The level of a signal of an unknown type is not exact, and distortion can cause it. Thus the program uses a range from zero to its largest possible level.
- In mono, channels from 20 kHz are possible. overseer does not find those below 60 kHz, so the result for the sum is `NotSure` or `Outside`.

## Which Anatel act applies

- [Ato nº 8104/2022](https://informacoes.anatel.gov.br/legislacao/atos-de-requisitos-tecnicos-de-gestao-do-espectro/2022/1687-ato-8104), changed by Ato nº 17277/2023, is for stations on air. It applies to FM, community radio and the other services with FM.
- [Ato nº 6554/2020](https://informacoes.anatel.gov.br/legislacao/atos-de-certificacao-de-produtos/2020/1482-ato-6554), changed by Ato nº 21/2024, is for the certification of transmitters. overseer does not use it. Its limits for the pilot and for the 110 % are the same.
- Resolução nº 67/1998 is not in force. Resolução nº 721/2020 revoked it.

The values were compared with the text on the Anatel website on 2 January 2027. Do this again before a release.

## Uncertainty in the example

The example `fm-tuner` shows the two results for each value. It uses these uncertainties:

| Value | Uncertainty |
|---|---|
| Carrier and pilot frequency | The crystal and the measurement. Refer to [Crystal error](fm-tuner.md#crystal-error) |
| Deviation | 2 kHz up to 80 kHz, 5 % above (SM.1268-5, Table 3) |
| MPX power | 0.2 dB from -2 to +2 dBr, 0.4 dB for other values (SM.1268-5, Table 4) |
| Pilot deviation | 0.1 kHz. This is an estimate, without a calibrated instrument |

Noise, reflections and other stations change the deviation, the MPX power, the pilot deviation and the secondary channels. The program examines the [reflections](multipath.md), but it cannot examine the other conditions yet. Thus these results are "not sure" until you confirm that the reception agrees with SM.1268-5, Annex 2, § 2:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 900 --ppm -2.66 0.26 --good-reception
```

If the reflections are too strong, these results stay "not sure", also with `--good-reception`. If the program is not sure about the reflections, the option also confirms that they are weak.

For the ITU, use 900 s or more. The Anatel deviation needs 61 s or more.

## Limits for later measurements

The code does not contain these limits, because their measurements do not exist yet. RDS is different: overseer measures it, but it uses the standard IEC 62106 for RDS. The items are in Anexo I of Ato nº 8104/2022, if the table does not show a different one.

| Measurement | Anatel limit | Item |
|---|---|---|
| Stereo separation, 50 Hz to 15 kHz | Better than 29.7 dB | 1.1.7, note |
| Crosstalk between the main and the stereo channel | 40 dB below 90 % modulation | 1.1.7 m, n |
| Stereo subcarrier | 38 000 Hz ±4 Hz, residual modulation less than 1 % | 1.1.7 c, e |
| Range of the secondary channels | 53 to 99 kHz in stereo, 20 to 99 kHz in mono | 1.1.8 a |
| RDS subcarrier | 57 kHz ±6 Hz, phase ±10° from the third harmonic of the pilot | Anexo III, 4.1 and 4.2 |
| Audio distortion, 50 Hz to 15 kHz | 2.5 % | 1.1.4 |
| FM noise, 50 Hz to 15 kHz | 54 dB below 100 % modulation | 1.1.5 a |
| AM noise, 50 Hz to 15 kHz | 50 dB below 100 % modulation | 1.1.5 b |
| Emissions, 120 to 240 kHz from the carrier | 25 dB below the carrier | 1.1.6 |
| Emissions, more than 240 and up to 600 kHz | 35 dB below the carrier | 1.1.6 |
| Emissions, more than 600 kHz | 73 + P dB below the carrier, not more than 80 dB. P is the power in dBk | 1.1.6 |
