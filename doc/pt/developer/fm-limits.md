<!-- en: 54f57c2b21a5864c -->
# Limites de FM

O `crates/overseer-rules` compara as [medições de FM](fm-modulation.md) com os limites da UIT e da Anatel. Os dois resultados são separados, porque uma estação pode cumprir um e não cumprir o outro.

## Resultados

| `Verdict` | Significado |
|---|---|
| `Inside` | Todos os valores possíveis estão dentro do limite |
| `NotSure` | A medição não consegue dar uma resposta |
| `Outside` | Todos os valores possíveis estão fora do limite |

Cada valor tem uma incerteza, que é um `Interval`. Por isso, um valor perto de um limite é `NotSure`. Use `Interval::UNKNOWN` para um valor que não está disponível ou não é confiável.

## Limites no código

| Medição | UIT | Anatel, Ato nº 8104/2022, Anexo I |
|---|---|---|
| Portadora | ±2000 Hz, ou ±3000 Hz até 50 W (SM.1045-1, Tabela 1) | ±2000 Hz (1.1.2) |
| Desvio | 75 kHz: no máximo 0,000001 das amostras acima de 77 kHz, em 15 minutos ou mais (SM.1268-5, Anexo 2) | Picos frequentes até 75 kHz (2.2), ou até 82,5 kHz para estéreo com canal secundário (1.1.8 e) |
| Potência MPX | 0 dBr em cada 60 s (BS.412-9, 2.5.1) | Sem limite |
| Desvio do piloto | 8 % a 10 % de 75 kHz: 6,0 a 7,5 kHz (BS.450-4, 2.2.2.4) | O mesmo (1.1.7 b) |
| Frequência do piloto | 19 000 Hz ±2 Hz, a metade de 38 kHz ±4 Hz (BS.450-4, 2.2.2) | 19 000 Hz ±2 Hz (1.1.7 b) |
| Canais secundários com o RDS, soma dos níveis | Sem limite no código | 20 % (15 kHz) em estéreo, 30 % (22,5 kHz) em mono (1.1.8 c) |
| Canais secundários acima de 75 kHz, soma dos níveis | Sem limite no código | 10 % (7,5 kHz) (1.1.8 d) |

O programa não conhece a potência da estação. Por isso, para a UIT, um erro da portadora entre 2000 Hz e 3000 Hz é `NotSure`.

### O limite de desvio da Anatel

- Um pico é frequente se ocorre mais de 15 vezes em um minuto. A Anatel permite picos raros acima do limite.
- O limite de 110 % (82,5 kHz) vale somente se a estação tem estéreo e um canal secundário de 53 a 99 kHz, por exemplo RDS. A UIT não tem essa exceção.
- O overseer [detecta o RDS](rds.md). Ele também detecta [outros sinais](secondary-channels.md), mas a distorção pode causá-los. Por isso, para uma estação estéreo sem RDS, um valor entre 75 kHz e 82,5 kHz é `NotSure`.
- O ato não dá um método nem um tempo mínimo. O resultado vale somente para o tempo da medição.

### Os canais secundários

- A soma contém o RDS e todos os sinais que o overseer [encontra de 60 a 99 kHz](secondary-channels.md).
- O nível de um sinal de tipo desconhecido não é exato, e a distorção pode causá-lo. Por isso, o programa usa uma faixa de zero até o seu maior nível possível.
- Em mono, são possíveis canais a partir de 20 kHz. O overseer não encontra os que estão abaixo de 60 kHz, por isso o resultado da soma é `NotSure` ou `Outside`.

## Qual ato da Anatel se aplica

- O [Ato nº 8104/2022](https://informacoes.anatel.gov.br/legislacao/atos-de-requisitos-tecnicos-de-gestao-do-espectro/2022/1687-ato-8104), alterado pelo Ato nº 17277/2023, é para estações no ar. Ele se aplica a FM, a rádios comunitárias e aos outros serviços com FM.
- O [Ato nº 6554/2020](https://informacoes.anatel.gov.br/legislacao/atos-de-certificacao-de-produtos/2020/1482-ato-6554), alterado pelo Ato nº 21/2024, é para a certificação de transmissores. O overseer não o usa. Os seus limites para o piloto e para os 110 % são os mesmos.
- A Resolução nº 67/1998 não está em vigor. A Resolução nº 721/2020 a revogou.

Os valores foram comparados com o texto no site da Anatel em 2 de janeiro de 2027. Faça isso de novo antes de um lançamento.

## Incerteza no exemplo

O exemplo `fm-tuner` mostra os dois resultados para cada valor. Ele usa estas incertezas:

| Valor | Incerteza |
|---|---|
| Portadora e frequência do piloto | O cristal e a medição. Consulte [Erro do cristal](fm-tuner.md#erro-do-cristal) |
| Desvio | 2 kHz até 80 kHz, 5 % acima (SM.1268-5, Tabela 3) |
| Potência MPX | 0,2 dB de -2 a +2 dBr, 0,4 dB para outros valores (SM.1268-5, Tabela 4) |
| Desvio do piloto | 0,1 kHz. É uma estimativa, sem um instrumento calibrado |

O ruído, as reflexões e outras estações mudam o desvio, a potência MPX, o desvio do piloto e os canais secundários. O programa examina as [reflexões](multipath.md), mas ainda não consegue examinar as outras condições. Por isso, esses resultados são "not sure" (sem certeza) até que você confirme que a recepção cumpre a SM.1268-5, Anexo 2, § 2:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 900 --ppm -2.66 0.26 --good-reception
```

Se as reflexões são fortes demais, esses resultados continuam "not sure", também com `--good-reception`. Se o programa não tem certeza sobre as reflexões, a opção também confirma que elas são fracas.

Para a UIT, use 900 s ou mais. O desvio da Anatel precisa de 61 s ou mais.

## Limites para medições futuras

O código não contém estes limites, porque as suas medições ainda não existem. O RDS é diferente: o overseer o mede, mas usa a norma IEC 62106 para o RDS. Todos os itens estão no Anexo I do Ato nº 8104/2022, exceto onde indicado.

| Medição | Limite da Anatel | Item |
|---|---|---|
| Separação estéreo, 50 Hz a 15 kHz | Melhor que 29,7 dB | 1.1.7, observação |
| Diafonia entre o canal principal e o estereofônico | 40 dB abaixo de 90 % de modulação | 1.1.7 m, n |
| Subportadora estereofônica | 38 000 Hz ±4 Hz, modulação residual menor que 1 % | 1.1.7 c, e |
| Faixa dos canais secundários | 53 a 99 kHz em estéreo, 20 a 99 kHz em mono | 1.1.8 a |
| Subportadora de RDS | 57 kHz ±6 Hz, fase ±10° em relação ao terceiro harmônico do piloto | Anexo III, 4.1 e 4.2 |
| Distorção de áudio, 50 Hz a 15 kHz | 2,5 % | 1.1.4 |
| Ruído FM, 50 Hz a 15 kHz | 54 dB abaixo de 100 % de modulação | 1.1.5 a |
| Ruído AM, 50 Hz a 15 kHz | 50 dB abaixo de 100 % de modulação | 1.1.5 b |
| Emissões, 120 a 240 kHz da portadora | 25 dB abaixo da portadora | 1.1.6 |
| Emissões, mais de 240 até 600 kHz | 35 dB abaixo da portadora | 1.1.6 |
| Emissões, mais de 600 kHz | 73 + P dB abaixo da portadora, no máximo 80 dB. P é a potência em dBk | 1.1.6 |
