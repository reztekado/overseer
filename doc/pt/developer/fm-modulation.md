<!-- en: 8a0c268ea9eaf448 -->
# Modulação FM

O `overseer_fm::modulation::Meter` mede o sinal MPX do [Sintonizador FM](fm-tuner.md). Ele dá a frequência da portadora, o pico do desvio, a potência MPX e o piloto estéreo. Os métodos são os da Recomendação ITU-R SM.1268-5, Anexo 2.

O medidor só dá os valores. O `crates/overseer-rules` os compara com os limites. Consulte [Limites de FM](fm-limits.md).

## Valores

| Função | Valor | Tempo |
|---|---|---|
| `carrier_hz` | Frequência média da portadora, em Hz em relação à frequência da estação | 1 s |
| `peaks` | Maior desvio acima e abaixo da portadora, em Hz | 1 s |
| `pilot` | Desvio e frequência do piloto, em Hz | 1 s |
| `power_dbr` | Potência MPX | 60 s |
| `short_power_dbr` | Potência MPX, apenas informativa | 1 s |
| `largest_power_dbr` | Maior valor de `power_dbr` | Desde o início ou o último `reset` |
| `frequent_peak_hz` | Desvio que mais de 15 picos atingiram, em Hz | 60 s |
| `largest_frequent_peak_hz` | Maior valor de `frequent_peak_hz` | Desde o início ou o último `reset` |
| `statistics` | Distribuição do desvio em passos de 1 kHz, e os maiores picos | Desde o início ou o último `reset` |

Um valor é `None` até que o medidor tenha sinal suficiente. Os picos começam um segundo depois da portadora, porque o medidor precisa conhecer a portadora primeiro.

## Métodos

**Portadora.** O medidor calcula uma média com uma janela de Hann de um segundo. Assim, os graves quase não têm efeito: um tom de 20 Hz com o desvio de 75 kHz muda o resultado em menos de 2,4 Hz.

**Pico do desvio.** O valor mais alto está quase sempre entre duas amostras. O medidor calcula a curva entre as amostras perto de cada valor alto. Ele mede toda a banda do sintonizador, sem atraso de detector, e não ignora picos curtos. A recomendação usa o máximo.

**Picos frequentes.** A Anatel ignora picos que ocorrem até 15 vezes em um minuto, mas não diz como contá-los. O medidor usa o maior desvio em cada 10 ms dos últimos 60 s, e dá o 16º maior desses valores. Esta é uma escolha do overseer. Um pico longo pode contar mais de uma vez.

**Distribuição.** `part_above(77)` dá a parte das amostras com um desvio de 77 kHz ou mais. A recomendação usa o valor 0,000001 (1e-6) e um tempo de 15 minutos ou mais. A distribuição usa as amostras, e não a curva entre elas.

**Potência MPX.** 0 dBr é a potência de um seno com o pico de desvio de 19 kHz. O valor é a média dos últimos 60 s, e muda a cada 0,1 s.

**Piloto.** O medidor compara o sinal com um tom de 19 kHz. Ele primeiro encontra a frequência e a corrige, e assim um erro de frequência não diminui o nível. A frequência depende do relógio do receptor: um erro de 1 ppm a muda em 0,019 Hz. Para corrigir isso, consulte [Erro do cristal](fm-tuner.md#erro-do-cristal). Abaixo de 750 Hz de desvio, o medidor não dá a frequência.

## Uso

1. Crie um `Meter` com `Tuner::sample_rate()`.
2. Chame `process` com a saída do sintonizador. O tamanho dos blocos não muda os resultados.
3. Depois de uma lacuna, chame `restart`. Isso mantém a distribuição e os maiores valores.
4. Para uma nova estação, crie um novo `Meter`. Para começar uma nova medição da mesma estação, chame `reset`.

O exemplo `fm-tuner` mostra todos os valores. Consulte [Sintonizador FM](fm-tuner.md).

## Exatidão

Os testes usam estações calculadas. "Caminho completo" é um receptor com 8 bits e ruído, no nível de -3 dB.

| Teste | Resultado | Limite no teste |
|---|---|---|
| Curva entre as amostras, tons de 19 kHz a 120 kHz | erro menor que 0,005 % | 0,005 % |
| Caminho completo, portadora | erro menor que 1 Hz | 1 Hz |
| Caminho completo, nível do piloto, com áudio e RDS | erro menor que 2 Hz | 2 Hz |
| Caminho completo, frequência do piloto | erro menor que 0,005 Hz | 0,005 Hz |
| Caminho completo, potência MPX | erro menor que 0,001 dB | 0,005 dB |
| Caminho completo, pico do desvio de 20 kHz a 100 kHz | 0,4 a 0,5 kHz acima | 0,9 kHz |
| Distribuição de um seno | erro menor que 0,001 | 0,001 |

A recomendação permite um erro de 2 kHz para desvios de até 80 kHz, e de 0,2 dB para a potência MPX perto de 0 dBr.

Todos os processadores dão o mesmo resultado.

## Limites conhecidos

- **O ruído aumenta o pico do desvio.** No teste, são 0,4 a 0,5 kHz. Uma estação fraca tem um erro maior.
- **A recepção por vários caminhos (multipath) e uma estação forte a 200 kHz de distância também mudam os valores.** O medidor não as detecta. Outra parte [detecta a recepção por vários caminhos](multipath.md).
- Não houve comparação com um instrumento FM calibrado, nem teste de velocidade em um Raspberry Pi.
