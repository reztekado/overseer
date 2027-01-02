<!-- en: c0010070c4dd395d -->
# Receptor de RDS

O `overseer_fm::rds::Receiver` encontra os dados de RDS no sinal MPX do [sintonizador FM](fm-tuner.md). Ele também mede o nível, a frequência e a fase da subportadora. O `overseer_fm::rds::data::Decoder` dá o significado dos dados.

A fonte é a norma IEC 62106, partes 1 (2018), 2 (2021), 4 (2018) e 6 (2023). O nosso resumo dela está em [Referência da norma RDS](../../rds-standard-reference.md) (em inglês).

## Etapas

| Etapa | Código em `rds` | Resultado |
|---|---|---|
| 1. Mover 57 kHz para a frequência zero, e filtrar | `front` | Amostras I e Q, 12 kS/s |
| 2. Filtrar com a forma de símbolo da norma, e encontrar o tempo de cada símbolo | `timing` | 1187,5 símbolos por segundo |
| 3. Encontrar a frequência e a fase da subportadora suprimida | `carrier` | Nível e sinal de cada símbolo |
| 4. Encontrar os blocos, e corrigir erros | `blocks` | Grupos de quatro blocos |
| 5. Decodificar os grupos | `data`, `text`, `frequencies` | Nome da estação, RadioText e os outros dados |

**O receptor não precisa do piloto.** Ele encontra a subportadora a partir do próprio sinal RDS. Assim, ele também funciona com uma estação mono, e com uma estação que não sincroniza o RDS com o piloto.

**As etapas 2 e 3 não têm malha de controle.** Cada valor vem do sinal antes e depois dele. Assim, não há tempo de sincronização, e um erro constante de frequência não tem efeito. O custo é um atraso de aproximadamente 0,9 s.

**Correção de erros.** Os dados são a diferença entre dois símbolos, por isso um símbolo errado dá dois bits errados. O receptor corrige somente um símbolo errado em um bloco, e somente se esse símbolo tinha menos da metade do nível médio. A norma permite corrigir mais bits, mas assim dados errados são mais frequentes.

**Início.** A posição dos blocos é conhecida depois de três blocos corretos, nas distâncias corretas, entre os últimos cinco. O ruído sozinho causa isso muito raramente, e o receptor então encontra o seu erro em aproximadamente 1 s.

## Medições

`Receiver::measurement` dá os valores do último segundo. Ele dá `None` até que a posição dos blocos seja conhecida.

| Valor | Definição |
|---|---|
| `deviation_hz` | Desvio de pico do RDS para uma mensagem de zeros, sem ruído. É assim que a norma define o nível. Os picos de outras mensagens são no máximo 2 % maiores |
| `frequency_hz` | Frequência da subportadora suprimida. O erro do cristal do receptor muda esse valor |
| `signal_to_noise_db` | Nível de um símbolo comparado com o seu ruído |
| `phase` | Ângulo entre a subportadora e o terceiro harmônico do piloto, de -45 a 135 graus. A norma pede 0 ou 90 graus, ±10 graus |

O nível e a fase têm uma incerteza para uma probabilidade de 95 %. Ela contém o ruído do sinal e uma parte constante: 2 % do nível, e 0,5 grau. A parte constante é uma estimativa, porque não houve comparação com um instrumento calibrado. Alguns codificadores não têm a forma de símbolo exata da norma. Em uma estação real, o nível ficou 0,9 % abaixo por causa disso.

`Receiver::blocks` dá a taxa de erros. Ele conta os erros antes da correção. `counts` tem todos os blocos desde o início, e `error_rate` tem os últimos 10 s.

`Receiver::has_rds` informa se o sinal contém RDS. A comparação com os [limites da Anatel](fm-limits.md) usa isso.

## Dados

O decodificador usa um valor somente depois de recebê-lo duas vezes, ou quando o texto está completo. O relógio e os dados de outras estações são exceções: um grupo correto é suficiente. Uma identificação de programa diferente remove todos os dados.

| Dados | Grupos |
|---|---|
| Identificação do programa (PI), tipo de programa (PTY), programa de trânsito (TP) | Todos |
| Nome da estação (PS), anúncio de trânsito (TA), tipo de programa dinâmico | 0A, 0B, 15B |
| Frequências alternativas (AF), métodos A e B | 0A, e a aplicação 0x6365 para frequências a partir de 64,1 MHz |
| Código de país estendido (ECC), atuador de ligação | 1A |
| RadioText (RT) | 2A, 2B |
| Aplicações de dados abertas (ODA) | 3A |
| Relógio (CT) | 4A |
| Nome do tipo de programa (PTYN) | 10A |
| Outras estações (EON) | 14A, 14B |
| Nome longo da estação | 15A |
| Partes marcadas do RadioText (RT+), RadioText aprimorado (eRT) | O grupo que o 3A informa |

`name_changes` conta as mudanças do nome da estação. A norma pede um nome que não muda.

## Uso

1. Crie um `Receiver` com `Tuner::sample_rate()`, e um `Decoder` com a frequência da estação.
2. Chame `process` com a saída do sintonizador. Entregue cada grupo a `Decoder::add`.
3. Depois de uma lacuna, chame `restart`.
4. Para uma nova estação, crie um novo `Receiver` e um novo `Decoder`.

O exemplo `fm-tuner` mostra todos os valores. Consulte [Sintonizador FM](fm-tuner.md). Use 70 s ou mais para receber o relógio, porque uma estação o envia uma vez por minuto:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 70
```

## Exatidão

Os testes usam estações calculadas com dados e valores conhecidos:

| Teste | Resultado | Limite no teste |
|---|---|---|
| Nível de 1 a 7,5 kHz, sem ruído | erro menor que 0,02 % | 0,1 % |
| Frequência, sem ruído | erro menor que 0,0001 Hz | 0,001 Hz |
| Fase, sem ruído | erro menor que 0,001 grau | 0,1 grau |
| Blocos com erros, relação sinal-ruído de 10 dB | 1,8 % (receptor perfeito: 2,1 %) | 3,5 % |
| Blocos com erros, relação sinal-ruído de 8,6 dB | 10,2 % (receptor perfeito: 9,2 %) | 12 % |
| Caminho completo com 8 bits, sinal estéreo forte perto de 53 kHz, nível de 2 kHz | erro do nível menor que 7 Hz, nenhum bloco errado | 20 Hz |
| O mesmo com um erro do cristal de 100 ppm | erro da fase de 0,2 grau | A incerteza |

Com erros aleatórios, as pequenas diferenças em relação a um receptor perfeito não são importantes.

## Limites conhecidos

- O receptor não decodifica as subportadoras superiores do RDS2. Outra parte [as encontra e mede](secondary-channels.md).
- As mensagens do Traffic Message Channel (TMC) estão em outra norma. O decodificador só mostra que a estação tem essa aplicação.
- O decodificador não compara o relógio com a hora correta, e não dá o nome do país.
- Reflexões (multipath) mudam o nível e a fase. O receptor não as detecta. Outra parte [as detecta](multipath.md).
- Não houve comparação com um instrumento calibrado, nem teste de velocidade em um Raspberry Pi.
