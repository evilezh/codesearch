import React from "react";

interface CardProps {
  title: string;
}

type CardVariant = "primary" | "secondary";

function CardView(props: CardProps): JSX.Element {
  return <div>{props.title}</div>;
}
