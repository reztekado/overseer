<!-- en: bae3f4d9165a6ab2 -->
# Sintonizador FM

O sintonizador transforma as amostras de um receptor no sinal MPX de uma estação FM. O sinal MPX contém o áudio, o piloto, o sinal de diferença estéreo e o RDS. As medições de FM usam esse sinal. Consulte [Modulação FM](fm-modulation.md).

O código está em `crates/overseer-fm`. Para o RDS, consulte [Receptor de RDS](rds.md). Para o áudio, consulte [Decodificador estéreo](fm-stereo.md).

## Etapas

| Etapa | Código | Resultado |
|---|---|---|
| 1. Selecionar a estação | `overseer_dsp::decimate` | Amostras I e Q, 480 kS/s |
| 2. Calcular o ângulo entre cada duas amostras | `overseer_fm::demodulator` | Frequência média entre as amostras |
| 3. Filtrar | `overseer_fm::demodulator` | Sinal MPX de 0 a 100 kHz |
| 4. Subtrair o desvio conhecido do receptor | `overseer_fm::tuner` | Diferença em relação à frequência da estação, em Hz |

O ângulo é a média exata da frequência entre duas amostras. Assim, uma modulação forte não causa distorção. Mas uma média diminui as frequências altas, em 0,2 dB a 57 kHz. O filtro da etapa 3 corrige isso. Ele também remove o ruído acima de 120 kHz.

O sintonizador não tem de-ênfase, ganho automático nem redução de ruído, porque as medições precisam do sinal original.

## Uso

1. Coloque o centro do receptor 600 kHz acima ou abaixo da estação, com 2,4 MS/s.
2. Crie um `Tuner` com a frequência da estação e os valores reais do receptor. Se você conhece o erro do cristal, use `Settings::corrected`.
3. Chame `process` com as amostras. O tamanho dos blocos não muda os resultados.
4. Depois de uma lacuna, chame `restart` antes de processar o próximo bloco.

A saída está em Hz. A sua média é o erro de frequência da portadora. A diferença em relação à média é o desvio de frequência.

A amostra de saída `n` tem o tempo da amostra `5 n + 79,5` do receptor.

Para fazer um teste, use este comando com um dongle, ou com uma gravação do programa `rtl_sdr`, a sua estação e o seu centro em MHz:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 recording.bin 105.1
```

Ele mostra o nível, a portadora, o piloto, o desvio, a potência MPX, o efeito das [reflexões](multipath.md), os níveis do [áudio](fm-stereo.md), o RDS e os [sinais acima do RDS](secondary-channels.md). Uma gravação precisa ter mais de 2 s. Ele também compara os valores com os limites da UIT e da Anatel. Consulte [Limites de FM](fm-limits.md).

## Erro do cristal

O cristal do receptor controla todas as frequências. O seu erro é dado em ppm (partes por milhão): 1 ppm são 100 Hz em 100 MHz. O erro é negativo se o cristal é lento demais. Nesse caso, uma estação parece estar em uma frequência alta demais.

Se você mediu o erro, informe-o ao programa junto com a sua incerteza:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 --ppm -2.66 0.26
```

O programa corrige o centro e a taxa de amostragem, e mostra a portadora com a sua incerteza, por exemplo `-54 Hz ±32 Hz`. A incerteza é a soma da incerteza do cristal e de 4 Hz da medição. Sem `--ppm`, não há correção, e a incerteza é a tolerância do cristal:

| Receptor | Tolerância | Em 100 MHz |
|---|---|---|
| Dongle RTL-SDR Blog, se o dongle informa esse nome | 3 ppm | 300 Hz |
| Todos os outros dongles e todas as gravações | 100 ppm | 10 kHz |

Alguns dongles RTL-SDR Blog V3 informam um nome diferente. Se você sabe que o dongle é um desses V3, mas não mediu o seu erro, use `--ppm 0 3`.

No código, use `CrystalError::measured` ou `CrystalError::unknown`, e depois `Settings::corrected`.

### Medir o erro

O programa [kalibrate-rtl](https://github.com/steve-m/kalibrate-rtl) compara o cristal com estações base GSM. A sua última linha é, por exemplo, `average absolute error: -2.660 ppm`. Use esse número sem mudança, porque o sinal é o mesmo do overseer. O código-fonte do kalibrate-rtl e um teste em `crates/overseer-input/tests/calculated_station.rs` concordam nisso.

1. Deixe o dongle funcionando até que a sua temperatura fique estável.
2. Meça duas ou mais estações base.
3. Use a média dos resultados como o erro.
4. Para a incerteza, some estes valores:
   - a maior distância entre a média e um resultado
   - 0,05 ppm, a tolerância de uma estação base que o guia do kalibrate-rtl informa
   - a mudança que você espera pela temperatura e pela idade do cristal desde a medição.

A linha `average [min, max]` do kalibrate-rtl está em Hz. Ela mostra apenas o ruído de uma medição, e não é a incerteza completa.

## Exatidão

Os testes usam estações calculadas com valores conhecidos:

| Teste | Resultado | Limite no teste |
|---|---|---|
| Nível de 0 a 100 kHz | erro menor que 0,002 dB | 0,002 dB |
| Ruído de 120 kHz a 240 kHz | menor que -80 dB | -80 dB |
| Só o demodulador, seis tons, desvio de 75 kHz | erro menor que 2 Hz | 2 Hz |
| Caminho completo com 8 bits e ruído, cinco tons, nível de -3 dB | erro de cada tom menor que 0,5 Hz | 3 Hz |
| O mesmo com três outras estações, nível de -16 dB | erro de cada tom menor que 2,1 Hz | 10 Hz |
| Pico de um tom com o desvio de 75 kHz, nível de -3 dB | 0,5 kHz acima | 0,7 kHz |

A Recomendação ITU-R SM.1268-5 permite um erro de 2 kHz para desvios de até 80 kHz.

O ruído do receptor causa quase todo o erro do pico. Os testes comparam esse ruído com o de um demodulador ideal.

Todos os processadores dão o mesmo resultado para as mesmas amostras e os mesmos valores de filtro.

## Limites conhecidos

- **O ruído aumenta o pico do desvio.** Ele é maior se a estação é fraca.
- **Uma estação forte a 200 kHz de distância causa erros.** O filtro só remove os sinais a partir de 280 kHz.
- **A recepção por vários caminhos (multipath) muda o sinal.** O sintonizador não a corrige. Outra parte [a detecta](multipath.md).
- Não houve comparação com um instrumento FM calibrado, nem teste de velocidade em um Raspberry Pi.
